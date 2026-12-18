//! The in-game profile store. Native code owns live modules, Rust owns the
//! document schema, profile choice, migrations and durable changes on disk.
use crate::{STARTERS, overlay};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LIMIT: usize = 20;
const FILE: &str = "profile.json";
type Object = Map<String, Value>;

fn invalid() -> io::Error {
    ErrorKind::InvalidData.into()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    name: String,
    description: String,
    auto_switch: bool,
    server_matches: Vec<String>,
    is_default: bool,
    modified_at: i64,
}

impl Profile {
    fn from_document(doc: &Value, name: String) -> Self {
        let header = doc.get("profile").unwrap_or(doc);
        Self {
            // A copied profile belongs to its directory even if the embedded
            // name still references the original profile.
            name,
            description: header["description"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            auto_switch: header["autoSwitch"].as_bool().unwrap_or(true),
            server_matches: header["serverMatches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect(),
            is_default: header["isDefault"].as_bool().unwrap_or(false),
            modified_at: header["modifiedAt"].as_i64().unwrap_or(0),
        }
    }
}

fn choose<'a>(profiles: &'a [Profile], name: &str, address: Option<&str>) -> Option<&'a Profile> {
    let Some(address) = address else {
        return profiles
            .iter()
            .find(|p| p.name == name)
            .or_else(|| profiles.iter().find(|p| p.is_default))
            .or_else(|| profiles.first());
    };
    let haystack = format!("{address} {name}").to_lowercase();
    let mut longest = 0;
    let mut best = None;
    for profile in profiles.iter().filter(|p| p.auto_switch) {
        for rule in &profile.server_matches {
            let rule = rule.trim();
            if rule.len() > longest && haystack.contains(&rule.to_lowercase()) {
                longest = rule.len();
                best = Some(profile);
            }
        }
    }
    // A non-matching server must leave the player's manual selection intact.
    best
}

fn sanitize(name: &str) -> String {
    let replaced = name.replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_");
    let clean = replaced.trim_end_matches(['.', ' ']);
    let device = clean
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        device.as_str(),
        "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
    ) || ["LPT", "COM"].iter().any(|prefix| {
        device.strip_prefix(prefix).is_some_and(|s| {
            matches!(
                s,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if clean.is_empty() {
        "unnamed".into()
    } else if reserved {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}

// Never follow junctions or symlinks inside the managed profile tree.
fn regular(path: &Path, directory: bool) -> io::Result<bool> {
    let metadata = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        metadata => metadata?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid());
        }
    }
    if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
        return Err(invalid());
    }
    Ok(true)
}

fn folder(root: &Path, name: &str) -> io::Result<PathBuf> {
    if name != sanitize(name) {
        return Err(invalid());
    }
    let dir = root.join(name);
    regular(&dir, true)?;
    Ok(dir)
}

fn available(root: &Path, wanted: &str) -> io::Result<String> {
    let base = sanitize(wanted);
    for n in 1..=1000 {
        let candidate = if n == 1 {
            base.clone()
        } else {
            format!("{base} ({n})")
        };
        if !root.join(&candidate).try_exists()? {
            return Ok(candidate);
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn read(path: &Path) -> io::Result<Value> {
    if !regular(path, false)? {
        return Err(ErrorKind::NotFound.into());
    }
    let bytes = fs::read(path)?;
    Ok(serde_json::from_slice(
        bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
    )?)
}

fn write(path: &Path, document: &Value, create: bool) -> io::Result<()> {
    let parent = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(parent)?;
    if !create {
        regular(path, false)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(&serde_json::to_vec_pretty(document)?)?;
    file.as_file().sync_all()?;
    if create {
        file.persist_noclobber(path)?;
    } else {
        file.persist(path)?;
    }
    Ok(())
}

fn validate(doc: &Value) -> io::Result<()> {
    if !doc["modules"].is_object()
        || doc
            .get("formatVersion")
            .is_some_and(|v| !matches!(v.as_u64(), Some(0 | 1)))
    {
        return Err(invalid());
    }
    Ok(())
}

fn read_profile(root: &Path, name: &str) -> io::Result<Value> {
    let doc = read(&folder(root, name)?.join(FILE))?;
    validate(&doc)?;
    Ok(doc)
}

fn load(root: &Path) -> io::Result<Vec<Profile>> {
    fs::create_dir_all(root)?;
    for (name, starter) in STARTERS.as_object().ok_or_else(invalid)? {
        let Ok(dir) = folder(root, name) else {
            continue;
        };
        let path = dir.join(FILE);
        // Keep explicitly empty, hand-edited and damaged originals intact.
        if matches!(path.try_exists(), Ok(false)) {
            let mut document = starter.clone();
            document["profile"]["modifiedAt"] = json!(now());
            let _ = write(&path, &document, true);
        }
    }
    let mut profiles = vec![];
    for entry in fs::read_dir(root)?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if let Ok(doc) = read_profile(root, &name) {
            profiles.push(Profile::from_document(&doc, name));
        }
    }
    // Keep the shipped order and make same-length server rules deterministic.
    profiles.sort_by_key(|p| {
        (
            crate::PROFILES
                .iter()
                .position(|&s| p.name == s)
                .unwrap_or(usize::MAX),
            p.name.to_lowercase(),
        )
    });
    if !profiles.iter().any(|p| p.is_default)
        && let Some(first) = profiles.first_mut()
    {
        first.is_default = true;
    }
    Ok(profiles)
}

fn merge(target: &mut Value, update: Value) {
    match (target, update) {
        (Value::Object(fields), Value::Object(new)) => {
            for (key, value) in new {
                merge(fields.entry(key).or_insert(Value::Null), value);
            }
        }
        (field, value) => *field = value,
    }
}

fn document(profile: &Profile, modules: Object) -> Value {
    json!({"formatVersion":1,"profile":profile,"modules":modules})
}

fn save(root: &Path, mut profile: Profile, modules: Object) -> io::Result<Value> {
    let mut doc = read_profile(root, &profile.name)?;
    profile.modified_at = now();
    // Keep keys from newer modules and user metadata unknown to this build.
    merge(&mut doc, document(&profile, modules));
    write(&root.join(&profile.name).join(FILE), &doc, false)?;
    Ok(json!(profile))
}

fn import(root: &Path, mut doc: Value, wanted: Option<&str>) -> io::Result<Value> {
    validate(&doc)?;
    let wanted = wanted
        .or_else(|| doc["profile"]["name"].as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Imported profile");
    let mut profile = Profile::from_document(&doc, available(root, wanted)?);
    profile.is_default = false;
    profile.modified_at = now();
    merge(&mut doc["profile"], json!(profile));
    doc["formatVersion"] = json!(1);
    write(&root.join(&profile.name).join(FILE), &doc, true)?;
    Ok(json!(profile))
}

fn rename(root: &Path, old: &str, name: &str) -> io::Result<Value> {
    let mut doc = read_profile(root, old)?;
    let to = folder(root, name)?;
    if to.try_exists()? {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let from = root.join(old);
    let mut profile = Profile::from_document(&doc, name.into());
    profile.modified_at = now();
    merge(&mut doc["profile"], json!(profile));
    fs::rename(&from, &to)?;
    if let Err(e) = write(&to.join(FILE), &doc, false) {
        let _ = fs::rename(&to, &from);
        return Err(e);
    }
    Ok(json!(profile))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Version {
    id: String,
    label: String,
    created_at: i64,
}

fn history(root: &Path, name: &str) -> io::Result<PathBuf> {
    folder(&folder(root, name)?, "versions")
}

fn read_version(path: &Path) -> io::Result<Value> {
    let doc = read(path)?;
    validate(&doc)?;
    if !doc["createdAt"].is_i64() || doc.get("versionLabel").is_some_and(|v| !v.is_string()) {
        return Err(invalid());
    }
    Ok(doc)
}

fn versions(dir: &Path) -> io::Result<Vec<Version>> {
    let mut list = Vec::new();
    if !regular(dir, true)? {
        return Ok(list);
    }
    for entry in fs::read_dir(dir)?.flatten() {
        let Ok(filename) = entry.file_name().into_string() else {
            continue;
        };
        let Some(id) = filename.strip_suffix(".json").filter(|s| *s == sanitize(s)) else {
            continue;
        };
        if let Ok(doc) = read_version(&entry.path()) {
            list.push(Version {
                id: id.into(),
                label: doc["versionLabel"].as_str().unwrap_or("auto").into(),
                created_at: doc["createdAt"].as_i64().unwrap_or_default(),
            });
        }
    }
    list.sort_unstable_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(list)
}

#[cfg(windows)]
fn stamp() -> String {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t = Default::default();
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(not(windows))]
fn stamp() -> String {
    now().to_string()
}

fn snapshot(root: &Path, profile: Profile, modules: Object, label: String) -> io::Result<()> {
    let dir = history(root, &profile.name)?;
    let mut doc = document(&profile, modules);
    doc["versionLabel"] = label.into();
    doc["createdAt"] = now().into();
    let prefix = stamp();
    for n in 0..=9999 {
        let id = if n == 0 {
            prefix.clone()
        } else {
            format!("{prefix}_{n:04}")
        };
        let path = dir.join(format!("{id}.json"));
        if path.try_exists()? {
            continue;
        }
        match write(&path, &doc, true) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            result => result?,
        }
        for item in versions(&dir)?
            .into_iter()
            .filter(|v| v.id != id)
            .skip(LIMIT - 1)
        {
            fs::remove_file(dir.join(format!("{}.json", item.id)))?;
        }
        return Ok(());
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn config(path: &Path) -> io::Result<Value> {
    let result = if regular(path, false)? {
        read(path)?
    } else {
        json!({})
    };
    if !result.is_object() {
        return Err(invalid());
    }
    Ok(result)
}

fn load_config(mut defaults: Value, mut doc: Value) -> Value {
    // Older builds stored "fr" before language was a working preference.
    if doc["formatVersion"].as_u64().unwrap_or_default() == 0 {
        doc.as_object_mut().unwrap().remove("language");
    }
    if let Some(keys) = doc["keys"].as_object()
        && let Some(palette) = keys.get("palette")
    {
        overlay(&mut defaults["keys"]["search"], palette);
    }
    // Overlay only known fields of matching types. A broken key binding
    // should not prevent loading an unrelated theme or crash flag.
    overlay(&mut defaults, &doc);
    if doc["interface"].is_object() {
        defaults["interface"] = doc["interface"].take();
    }
    defaults["crashStreak"] = json!(
        doc["crashStreak"]
            .as_i64()
            .unwrap_or(0)
            .clamp(0, i32::MAX as i64)
    );
    defaults["formatVersion"] = json!(1);
    defaults
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_crash_count(previous: i32, faulted: bool) -> i32 {
    // A killed process leaves an unclean session, not a confirmed fault.
    if faulted {
        previous.max(0).saturating_add(1)
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn velyx_safe_mode(streak: i32) -> bool {
    streak >= 2
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
enum Request {
    LoadConfig {
        defaults: Value,
    },
    SaveConfig {
        values: Value,
    },
    WriteJson {
        document: Value,
    },
    Load,
    Choose {
        profiles: Vec<Profile>,
        name: String,
        address: Option<String>,
    },
    Read {
        name: String,
    },
    Save {
        profile: Profile,
        modules: Object,
    },
    Document {
        profile: Profile,
        modules: Object,
    },
    Create {
        name: String,
        source: String,
    },
    Import {
        document: Value,
    },
    ImportFile {
        source: PathBuf,
    },
    Remove {
        name: String,
    },
    Rename {
        from: String,
        to: String,
    },
    Snapshot {
        profile: Profile,
        modules: Object,
        label: String,
    },
    Versions {
        name: String,
    },
    ReadVersion {
        name: String,
        id: String,
    },
}

fn execute(root: &Path, request: Request) -> io::Result<Value> {
    use Request::*;
    match request {
        LoadConfig { defaults } => Ok(load_config(defaults, config(root)?)),
        SaveConfig { values } => {
            let mut original = config(root)?;
            if original["formatVersion"].as_u64().unwrap_or_default() > 1 {
                return Err(invalid());
            }
            merge(&mut original, values);
            original["formatVersion"] = json!(1);
            write(root, &original, false)?;
            Ok(json!(true))
        }
        WriteJson { document } => {
            write(root, &document, false)?;
            Ok(json!(true))
        }
        Choose {
            profiles,
            name,
            address,
        } => Ok(json!(choose(&profiles, &name, address.as_deref()))),
        Document { profile, modules } => Ok(document(&profile, modules)),
        op => {
            regular(root, true)?;
            match op {
                Load => Ok(json!(load(root)?)),
                Read { name } => read_profile(root, &name),
                Save { profile, modules } => save(root, profile, modules),
                Create { name, source } => {
                    let modules = if source.is_empty() {
                        json!({})
                    } else {
                        read_profile(root, &source)?["modules"].take()
                    };
                    let wanted = if name.is_empty() {
                        "New profile"
                    } else {
                        &name
                    };
                    import(root, json!({"modules":modules}), Some(wanted))
                }
                Import { document } => import(root, document, None),
                ImportFile { source } => import(root, read(&source)?, None),
                Rename { from, to } => rename(root, &from, &to),
                Remove { name } => {
                    let doc = read_profile(root, &name)?;
                    if Profile::from_document(&doc, name.clone()).is_default {
                        return Err(invalid());
                    }
                    fs::remove_dir_all(folder(root, &name)?)?;
                    Ok(json!(true))
                }
                Snapshot {
                    profile,
                    modules,
                    label,
                } => {
                    snapshot(root, profile, modules, label)?;
                    Ok(json!(true))
                }
                Versions { name } => Ok(json!(versions(&history(root, &name)?)?)),
                ReadVersion { name, id } => {
                    if id != sanitize(&id) {
                        return Err(invalid());
                    }
                    read_version(&history(root, &name)?.join(format!("{id}.json")))
                }
                _ => Err(invalid()),
            }
        }
    }
}

/// # Safety
/// Both pointers must reference NUL-terminated UTF-8 strings until this
/// call returns. Release a non-null result once with velyx_free_profile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velyx_profile_store(
    root: *const c_char,
    input: *const c_char,
) -> *mut c_char {
    if root.is_null() || input.is_null() {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(|| {
        let root = unsafe { CStr::from_ptr(root) }.to_str().ok()?;
        if root.is_empty() {
            return None;
        }
        let request = serde_json::from_slice(unsafe { CStr::from_ptr(input) }.to_bytes()).ok()?;
        let result = execute(Path::new(root), request).ok()?;
        Some(
            CString::new(serde_json::to_vec(&result).ok()?)
                .ok()?
                .into_raw(),
        )
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn call(root: &Path, request: Value) -> Option<Value> {
        let path = CString::new(root.to_str().unwrap()).unwrap();
        let data = CString::new(request.to_string()).unwrap();
        unsafe {
            let raw = velyx_profile_store(path.as_ptr(), data.as_ptr());
            if raw.is_null() {
                return None;
            }
            let out = serde_json::from_slice(CStr::from_ptr(raw).to_bytes()).unwrap();
            crate::velyx_free_profile(raw);
            Some(out)
        }
    }

    #[test]
    fn native_protocol_seeds_only_missing_starters_and_preserves_unknown_settings() {
        let root = tempdir().unwrap();
        let dir = root.path();
        let listing = call(dir, json!({"op":"load"})).unwrap();
        let names: Vec<_> = listing
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, crate::PROFILES);
        for name in crate::PROFILES {
            let doc = call(dir, json!({"op":"read","name":name})).unwrap();
            assert_eq!(doc["modules"], STARTERS[name]["modules"]);
        }
        let custom = json!({"name":"Global","author":"player","modules":{}});
        write(&dir.join("Global").join(FILE), &custom, false).unwrap();
        let selected=call(dir,json!({"op":"choose","profiles":call(dir,json!({"op":"load"})).unwrap(),"name":"deleted"})).unwrap();
        assert_eq!(selected["name"], "Global");
        assert_eq!(read_profile(dir, "Global").unwrap(), custom);
        let path = dir.join("Global").join(FILE);
        let mut custom = custom;
        custom["modules"] = json!({"fps":{"settings":{"extra":true}},"external":{"enabled":false}});
        write(&path, &custom, false).unwrap();
        let saved = call(
            dir,
            json!({"op":"save","profile":selected,"modules":{"fps":{"enabled":true}}}),
        )
        .unwrap();
        assert!(saved["modifiedAt"].as_i64().unwrap() > 0);
        let doc = read_profile(dir, "Global").unwrap();
        assert_eq!(doc["author"], "player");
        assert_eq!(doc["modules"]["fps"]["settings"]["extra"], true);
        assert_eq!(doc["modules"]["fps"]["enabled"], true);
        assert_eq!(doc["modules"]["external"]["enabled"], false);
    }

    #[test]
    fn custom_profile_copy_import_rename_and_delete_stay_in_their_own_folders() {
        let root = tempdir().unwrap();
        let dir = root.path();
        let imported = json!({"op":"import","document":{"profile":{"name":"Créatif","isDefault":true,"tag":"keep"},"modules":{"fps":{"enabled":true}}}});
        assert_eq!(call(dir, imported.clone()).unwrap()["isDefault"], false);
        assert_eq!(call(dir, imported).unwrap()["name"], "Créatif (2)");
        let copy = call(
            dir,
            json!({"op":"create","name":"copie","source":"Créatif"}),
        )
        .unwrap();
        assert_eq!(copy["serverMatches"], json!([]));
        assert_eq!(
            read_profile(dir, "copie").unwrap()["modules"]["fps"]["enabled"],
            true
        );
        assert!(call(dir, json!({"op":"rename","from":"Créatif","to":"../bad"})).is_none());
        assert!(call(dir, json!({"op":"rename","from":"Créatif","to":"copie"})).is_none());
        assert_eq!(
            call(
                dir,
                json!({"op":"rename","from":"Créatif","to":"Mon profil"})
            )
            .unwrap()["name"],
            "Mon profil"
        );
        assert_eq!(
            read_profile(dir, "Mon profil").unwrap()["profile"]["tag"],
            "keep"
        );
        assert_eq!(
            call(dir, json!({"op":"remove","name":"Mon profil"})),
            Some(json!(true))
        );
        assert!(read_profile(dir, "Mon profil").is_err());
        assert!(read_profile(dir, "Créatif (2)").is_ok());
        assert!(call(dir, json!({"op":"remove","name":".."})).is_none());
        assert!(call(dir, json!({"op":"import","document":{"modules":[]}})).is_none());
        assert!(call(dir, json!({"op":"create","name":"empty","source":"absent"})).is_none());
        assert_eq!(sanitize("CON.txt"), "_CON.txt");
    }

    #[test]
    fn switch_rules_prefer_longest_enabled_match_then_keep_manual_profile() {
        let mut first =
            Profile::from_document(&json!({"serverMatches":["","  ","ARENA"]}), "a".into());
        let second =
            Profile::from_document(&json!({"serverMatches":["arena.Example"]}), "b".into());
        let third = Profile::from_document(
            &json!({"autoSwitch":false,"serverMatches":["arena.example.net"]}),
            "c".into(),
        );
        first.is_default = true;
        let profiles = [first, second, third];
        assert_eq!(
            choose(&profiles, "", Some("ARENA.example.net"))
                .unwrap()
                .name,
            "b"
        );
        assert_eq!(choose(&profiles, "City Arena", Some("")).unwrap().name, "a");
        assert!(choose(&profiles, "open world", Some("")).is_none());
        assert_eq!(choose(&profiles, "missing", None).unwrap().name, "a");
        assert_eq!(choose(&profiles, "c", None).unwrap().name, "c");
    }

    #[test]
    fn versions_are_capped_and_unrelated_broken_files_remain_untouched() {
        let root = tempdir().unwrap();
        let dir = root.path();
        let profile = call(dir, json!({"op":"create","name":"exemple","source":""})).unwrap();
        let versions = history(dir, "exemple").unwrap();
        fs::create_dir_all(&versions).unwrap();
        fs::write(versions.join("broken.json"), "{").unwrap();
        for n in 0..=LIMIT {
            assert_eq!(
                call(
                    dir,
                    json!({"op":"snapshot","label":n.to_string(),"profile":profile,"modules":{}})
                ),
                Some(json!(true))
            );
        }
        let listing = call(dir, json!({"op":"versions","name":"exemple"})).unwrap();
        assert_eq!(listing.as_array().unwrap().len(), LIMIT);
        assert!(versions.join("broken.json").is_file());
        assert!(
            call(
                dir,
                json!({"op":"readVersion","name":"exemple","id":"../profile"})
            )
            .is_none()
        );
        assert!(
            call(
                dir,
                json!({"op":"readVersion","name":"exemple","id":"broken"})
            )
            .is_none()
        );
        let doc = call(
            dir,
            json!({"op":"readVersion","name":"exemple","id":listing[0]["id"]}),
        )
        .unwrap();
        assert_eq!(doc["versionLabel"], listing[0]["label"]);
    }

    #[test]
    fn config_migration_is_fieldwise_and_only_confirmed_crashes_count() {
        let root = tempdir().unwrap();
        let file = root.path().join("client.json");
        let defaults = json!({"language":"en","simpleMode":true,"theme":"Velyx","crashStreak":0,
            "keys":{"search":{"key":75,"ctrl":true,"mode":0}},"interface":{}});
        let doc = json!({"language":"fr","theme":"custom","simpleMode":"malformed","crashStreak":-8,"plugin":"preserve",
            "keys":{"palette":{"key":65},"search":{"ctrl":false,"key":300}},"interface":{"clickgui":{"enabled":true}}});
        write(&file, &doc, true).unwrap();
        let values = call(&file, json!({"op":"loadConfig","defaults":defaults})).unwrap();
        assert_eq!(values["language"], "en");
        assert_eq!(values["simpleMode"], true);
        assert_eq!(values["theme"], "custom");
        assert_eq!(values["crashStreak"], 0);
        assert_eq!(
            values["keys"]["search"],
            json!({"key":65,"ctrl":false,"mode":0})
        );
        assert_eq!(values["interface"], doc["interface"]);
        assert_eq!(
            call(&file, json!({"op":"saveConfig","values":values})),
            Some(json!(true))
        );
        assert_eq!(read(&file).unwrap()["plugin"], "preserve");
        assert_eq!(read(&file).unwrap()["formatVersion"], 1);
        assert_eq!(velyx_crash_count(2, false), 0);
        assert_eq!(velyx_crash_count(i32::MAX, true), i32::MAX);
        assert!(!velyx_safe_mode(1));
        assert!(velyx_safe_mode(velyx_crash_count(1, true)));
        fs::write(&file, b"{").unwrap();
        assert!(call(&file, json!({"op":"saveConfig","values":values})).is_none());
        assert_eq!(fs::read(&file).unwrap(), b"{");
    }

    #[cfg(unix)]
    #[test]
    fn profile_symlinks_are_excluded() {
        let root = tempdir().unwrap();
        let outside = tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("Global")).unwrap();
        let profiles = load(root.path()).unwrap();
        assert_eq!(profiles.len(), 3);
        assert!(!outside.path().join(FILE).exists());
    }
}
