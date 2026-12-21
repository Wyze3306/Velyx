use crate::i18n::t;
use crate::model::{Instance, Kind, read, valid_id, write};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Document;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub const GAME: &str = "Minecraft.Windows.exe";
const MANIFEST: &str = "AppxManifest.xml";

#[derive(Debug, Clone)]
pub struct Source {
    pub path: PathBuf,
    pub version: String,
    pub kind: Kind,
}

pub(crate) fn regular(path: &Path) -> Result<fs::Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions, cloud placeholders and symlinks must not lead the walk
        // out of the selected directory.
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            crate::trf!(
                "Reparse points are not supported ({})",
                "Point de redirection refusé ({})",
                path.display()
            )
        );
    }
    ensure!(
        meta.is_file() || meta.is_dir(),
        crate::trf!(
            "Links and special files are not supported ({})",
            "Lien ou fichier spécial refusé ({})",
            path.display()
        )
    );
    Ok(meta)
}

// Bound peak memory across concurrent installs. Check every byte even for
// same-length updates and detect an append during comparison.
#[cfg(any(bundled, test))]
pub fn same_contents(path: &Path, expected: &[u8]) -> std::io::Result<bool> {
    use std::io::Read;
    let mut input = fs::File::open(path)?;
    if input.metadata()?.len() != expected.len() as u64 {
        return Ok(false);
    }
    let mut buffer = [0; 64 * 1024];
    for block in expected.chunks(buffer.len()) {
        let data = &mut buffer[..block.len()];
        input.read_exact(data)?;
        if data != block {
            return Ok(false);
        }
    }
    Ok(input.read(&mut buffer[..1])? == 0)
}

pub fn managed(path: &Path) -> Result<()> {
    for p in [
        path.parent()
            .context(t("Parent folder not found", "Dossier parent absent"))?,
        path,
    ] {
        if p.try_exists()? {
            ensure!(
                regular(p)?.is_dir(),
                crate::trf!("Invalid folder ({})", "Dossier invalide ({})", p.display())
            );
        }
    }
    Ok(())
}

pub fn inspect(path: &Path) -> Result<Source> {
    ensure!(
        regular(path)?.is_dir()
            && regular(&path.join(GAME))
                .with_context(|| crate::trf!(
                    "{GAME} was not found in {}",
                    "{GAME} absent dans {}",
                    path.display()
                ))?
                .len()
                > 0,
        t(
            "The Minecraft executable is missing or empty",
            "Exécutable Minecraft absent ou vide"
        )
    );
    let gdk = path.join("MicrosoftGame.Config");
    let appx = path.join(MANIFEST);
    let config = if gdk.is_file() { &gdk } else { &appx };
    regular(config).context(t(
        "AppxManifest.xml or MicrosoftGame.Config is required",
        "AppxManifest.xml ou MicrosoftGame.Config requis",
    ))?;
    let xml = fs::read_to_string(config)?;
    let doc = Document::parse(&xml).context(t(
        "Could not read the Minecraft manifest",
        "Manifeste Minecraft illisible",
    ))?;
    let id = doc
        .descendants()
        .find(|n| n.has_tag_name("Identity"))
        .context(t(
            "The manifest is missing its Identity element",
            "Identity manquante",
        ))?;
    let version = id.attribute("Version").unwrap_or("local").to_string();
    // AppX package and executable version numbers can differ. The client
    // selects its compatibility pack using the executable's file version.
    #[cfg(windows)]
    let version = crate::platform::file_version(&path.join(GAME)).unwrap_or(version);
    let helper = doc.descendants().any(|n| {
        n.has_tag_name("Application")
            && n.attribute("Executable")
                .is_some_and(|s| s.to_ascii_lowercase().ends_with("gamelaunchhelper.exe"))
    });
    let kind = if config == &gdk || helper {
        Kind::Gdk
    } else {
        Kind::Uwp
    };
    Ok(Source {
        path: path.to_path_buf(),
        version,
        kind,
    })
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Rewrite only the identity and visible name of a loose UWP package.
/// Preserve namespaces, comments, application IDs and the publisher verbatim.
fn patch(xml: &str, id: &str, label: &str) -> Result<String> {
    ensure!(
        valid_id(id),
        t("Invalid instance ID", "Identifiant invalide")
    );
    let doc = Document::parse(xml)?;
    let pkg = doc.root_element();
    let identity = pkg
        .children()
        .find(|n| n.has_tag_name("Identity"))
        .context(t(
            "The manifest is missing its Identity element",
            "Identity absente",
        ))?;
    let name = identity.attribute_node("Name").context(t(
        "The manifest is missing Identity.Name",
        "Identity.Name absent",
    ))?;
    let mut edits = vec![(name.range_value(), format!("Velyx.{id}"))];
    let display = escape(&format!("Minecraft - {label}"));
    for node in pkg.descendants() {
        if node.has_tag_name("DisplayName")
            && node.parent().is_some_and(|p| p.has_tag_name("Properties"))
            && let Some(text) = node.first_child().filter(|n| n.is_text())
        {
            edits.push((text.range(), display.clone()));
        }
        if node.has_tag_name("VisualElements")
            && let Some(a) = node.attribute_node("DisplayName")
        {
            edits.push((a.range_value(), display.clone()));
        }
    }
    edits.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut result = xml.to_owned();
    for (range, replacement) in edits {
        result.replace_range(range, &replacement);
    }
    Document::parse(&result)?;
    Ok(result)
}

pub fn validate_package(dir: &Path, id: &str) -> Result<()> {
    let xml = fs::read_to_string(dir.join(MANIFEST))?;
    let doc = Document::parse(&xml)?;
    let expected = format!("Velyx.{id}");
    ensure!(
        doc.root_element()
            .children()
            .any(|n| n.has_tag_name("Identity") && n.attribute("Name") == Some(&expected)),
        t(
            "The UWP package identity is incorrect. Reinstall this instance’s version.",
            "Identité UWP incorrecte. Réinstalle la version de cette instance."
        )
    );
    Ok(())
}

fn mirror(
    src: &Path,
    dest: &Path,
    links: bool,
    done: &mut usize,
    progress: &mut dyn FnMut(usize),
) -> Result<()> {
    for item in fs::read_dir(src)? {
        let item = item?;
        let from = item.path();
        let to = dest.join(item.file_name());
        let meta = regular(&from)?;
        if meta.is_dir() {
            fs::create_dir(&to)?;
            mirror(&from, &to, links, done, progress)?;
        } else {
            let name = item.file_name().to_string_lossy().to_ascii_lowercase();
            // The executable path identifies the process. Manifests/configs must
            // never be hard-linked, even if a future version edits them in place.
            let shared_asset = links
                && ![".xml", ".config", ".exe", ".json", ".ini", ".txt", ".dll"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix));
            if !shared_asset || fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to).with_context(|| {
                    crate::trf!("Could not copy {}", "Copie impossible ({})", from.display())
                })?;
            }
            *done += 1;
            if (*done).is_multiple_of(128) {
                progress(*done);
            }
        }
    }
    Ok(())
}

pub fn stage(
    root: &Path,
    source: &Source,
    instance: &Instance,
    links: bool,
    progress: &mut dyn FnMut(usize),
) -> Result<TempDir> {
    ensure!(
        valid_id(&instance.id),
        t("Invalid instance ID", "Identifiant invalide")
    );
    let parent = root.join("instances");
    managed(&instance.dir(root))?;
    fs::create_dir_all(&parent)?;
    let source_path = source.path.canonicalize()?;
    let parent_path = parent.canonicalize()?;
    ensure!(
        !parent_path.starts_with(&source_path) && !source_path.starts_with(&parent_path),
        t(
            "Choose an installation outside the instances folder.",
            "Choisis une installation en dehors du dossier des instances."
        )
    );
    let actual = inspect(&source.path)?;
    ensure!(
        actual.kind == source.kind && actual.version == source.version,
        t(
            "The source has changed. Refresh the version list.",
            "La source a changé. Actualise les versions."
        )
    );
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&parent)?;
    let mut count = 0;
    mirror(&source.path, stage.path(), links, &mut count, progress)?;
    progress(count);
    if source.kind == Kind::Uwp {
        let manifest = stage.path().join(MANIFEST);
        let xml = patch(
            &fs::read_to_string(&manifest)?,
            &instance.id,
            &instance.name,
        )?;
        if manifest.metadata()?.permissions().readonly() {
            // Only our private staging copy can be read-only here.
            fs::remove_file(&manifest).or_else(|_| clear_read_only(&manifest))?;
        }
        write(&manifest, xml.as_bytes())?;
        validate_package(stage.path(), &instance.id)?;
    }
    ensure!(
        inspect(stage.path())?.kind == source.kind,
        t("Incomplete copy", "Copie incomplète")
    );
    Ok(stage)
}

#[cfg(windows)]
#[allow(
    clippy::permissions_set_readonly_false,
    reason = "private Windows manifest copy only"
)]
fn clear_read_only(path: &Path) -> std::io::Result<()> {
    let mut permissions = path.metadata()?.permissions();
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}
#[cfg(not(windows))]
fn clear_read_only(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Keep the old install until registration *and* the library commit succeed.
pub fn replace(stage: TempDir, dest: &Path, commit: impl FnOnce() -> Result<()>) -> Result<()> {
    let old = dest.with_file_name(format!(
        ".previous-{}",
        dest.file_name().unwrap().to_string_lossy()
    ));
    ensure!(
        !old.try_exists()?,
        crate::trf!(
            "A previous installation is waiting to be recovered in {}",
            "Une installation à récupérer existe dans {}",
            old.display()
        )
    );
    let existed = dest.try_exists()?;
    if existed {
        inspect(dest).context(t("Velyx can’t identify the installation in this folder. Back it up before replacing it.", "Le dossier existant ne contient pas une installation reconnue. Sauvegarde-le avant de le remplacer."))?;
        fs::rename(dest, &old)?;
    }
    if let Err(e) = fs::rename(stage.path(), dest) {
        if existed {
            fs::rename(&old, dest)?;
        }
        return Err(e.into());
    }
    if let Err(error) = commit() {
        fs::rename(dest, stage.path()).context(t(
            "Could not restore the previous version",
            "Échec du retour à la version précédente",
        ))?;
        if existed {
            fs::rename(&old, dest)?;
        }
        return Err(error);
    }
    if existed {
        fs::remove_dir_all(&old).with_context(|| {
            crate::trf!(
                "Version installed. The previous copy still needs to be removed from {}",
                "Version installée. Ancienne copie à retirer dans {}",
                old.display()
            )
        })?;
    }
    Ok(())
}

pub fn seed_client(root: &Path, i: &Instance) -> Result<()> {
    let base = i.client(root);
    let payload = i.payload(root);
    managed(&payload)?;
    if base != payload {
        managed(base.parent().context(t(
            "LocalState folder not found",
            "Dossier LocalState absent",
        ))?)?;
    }
    managed(&base)?;
    fs::create_dir_all(&base)?;
    // Seed existing profiles only once, then let each client own its files.
    for name in ["profiles", "themes", "config"] {
        let target = base.join(name);
        let previous = payload.join(name);
        let source = if payload != base && previous.is_dir() {
            previous
        } else {
            root.join(name)
        };
        managed(&target)?;
        if !target.try_exists()? && source.is_dir() {
            regular(&source)?;
            let staging = tempfile::tempdir_in(&base)?;
            mirror(&source, staging.path(), false, &mut 0, &mut |_| {})?;
            fs::rename(staging.path(), target)?;
        }
    }
    Ok(())
}

pub fn setup_client(
    root: &Path,
    i: &Instance,
    language: &str,
    simple: bool,
    dark: bool,
) -> Result<()> {
    seed_client(root, i)?;
    let file = i.client(root).join("config/client.json");
    let mut config = read::<Value>(&file)?.unwrap_or_else(|| json!({}));
    if !config.is_object() {
        bail!(t(
            "Invalid client configuration",
            "Configuration du client invalide"
        ))
    }
    config["formatVersion"] = json!(1);
    config["simpleMode"] = json!(simple);
    config["launcherDark"] = json!(dark);
    if i.guided && config["onboardingCompleted"].is_null() {
        config["onboardingCompleted"] = json!(true);
    }
    if !i.profile.is_empty() {
        config["activeProfile"] = json!(i.profile);
    }
    if !config["language"].is_string() {
        config["language"] = json!(language);
    }
    write(&file, &serde_json::to_vec_pretty(&config)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_asset_checks_include_final_bytes_and_length() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("local.dat");
        let mut bytes = vec![42u8; 3 * 65536 + 15];
        fs::write(&path, &bytes)?;
        assert!(same_contents(&path, &bytes)?);
        assert!(!same_contents(&path, &bytes[1..])?);
        *bytes.last_mut().unwrap() = 1;
        assert!(!same_contents(&path, &bytes)?);
        fs::write(&path, [])?;
        assert!(same_contents(&path, &[])?);
        Ok(())
    }

    fn fixture(dir: &Path, executable: &str) -> Source {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(GAME), "fixture").unwrap();
        fs::write(dir.join(MANIFEST),format!(r#"<Package xmlns:uap="urn:test"><Identity Publisher="vendor" Name = 'Original' Version="1.26.5203.0"/><Properties><DisplayName>Bedrock</DisplayName></Properties><Applications><Application Id="OriginalApp" Executable="{executable}"><uap:VisualElements DisplayName="Old"/></Application></Applications></Package>"#)).unwrap();
        inspect(dir).unwrap()
    }
    #[test]
    fn gdk_issue_one_and_manifestless_builds_use_direct_launch() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(fixture(d.path(), "GameLaunchHelper.exe").kind, Kind::Gdk);
        fs::remove_file(d.path().join(MANIFEST)).unwrap();
        fs::write(
            d.path().join("MicrosoftGame.Config"),
            r#"<Game><Identity Version="1.26.52"/></Game>"#,
        )
        .unwrap();
        assert_eq!(inspect(d.path()).unwrap().kind, Kind::Gdk);
    }
    #[test]
    fn two_copies_preserve_source_and_roll_back_on_error() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Velyx");
        let s = fixture(&d.path().join("source"), GAME);
        let original = fs::read(s.path.join(MANIFEST)).unwrap();
        for id in ["a", "b"] {
            let i = Instance::new(
                id.into(),
                "A & B <été> '\"".into(),
                s.version.clone(),
                s.kind,
            );
            let dir = i.dir(&root);
            replace(
                stage(&root, &s, &i, true, &mut |_| {}).unwrap(),
                &dir,
                || Ok(()),
            )
            .unwrap();
            validate_package(&dir, id).unwrap();
            let xml = fs::read_to_string(dir.join(MANIFEST)).unwrap();
            assert!(xml.contains("A &amp; B &lt;été&gt;") && xml.contains("OriginalApp"));
            fs::write(dir.join("sentinel"), b"before").unwrap();
            assert!(
                replace(
                    stage(&root, &s, &i, false, &mut |_| {}).unwrap(),
                    &dir,
                    || bail!("failure")
                )
                .is_err()
            );
            assert_eq!(fs::read(dir.join("sentinel")).unwrap(), b"before");
        }
        assert_eq!(fs::read(s.path.join(MANIFEST)).unwrap(), original);
    }
    #[test]
    fn replacement_refuses_unrelated_files() {
        let d = tempfile::tempdir().unwrap();
        let other = d.path().join("old");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("world"), b"keep").unwrap();
        let stage = tempfile::tempdir_in(d.path()).unwrap();
        assert!(replace(stage, &other, || Ok(())).is_err());
        assert_eq!(fs::read(other.join("world")).unwrap(), b"keep");
    }

    #[test]
    fn client_data_is_scoped_and_not_reseeded() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        write(&root.join("profiles/A/profile.json"), b"{}").unwrap();
        for id in ["a", "b", "a"] {
            let i = Instance::new(id.into(), id.into(), String::new(), Kind::Gdk);
            setup_client(root, &i, "fr", id == "a", id == "b").unwrap();
            let config = read::<Value>(&i.client(root).join("config/client.json"))
                .unwrap()
                .unwrap();
            assert_eq!(config["simpleMode"], id == "a");
            assert_eq!(config["launcherDark"], id == "b");
            let file = i.client(root).join("profiles/A/profile.json");
            if id == "a" {
                fs::write(file, b"local").unwrap();
            } else {
                assert_eq!(fs::read(file).unwrap(), b"{}");
            }
        }
        assert_eq!(
            fs::read(root.join("profiles/A/profile.json")).unwrap(),
            b"{}"
        );
    }
    #[cfg(unix)]
    #[test]
    fn refuses_recursive_and_linked_sources() {
        let d = tempfile::tempdir().unwrap();
        let s = fixture(d.path(), GAME);
        let i = Instance::new("x".into(), "X".into(), "1".into(), Kind::Uwp);
        assert!(stage(d.path(), &s, &i, false, &mut |_| {}).is_err());
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), d.path().join("link")).unwrap();
        assert!(stage(other.path(), &s, &i, true, &mut |_| {}).is_err());
    }
}
