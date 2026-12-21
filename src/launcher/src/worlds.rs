//! The worlds of each instance and their backups.
//!
//! A world folder is only ever read here. Backing up writes a new archive,
//! restoring writes a new world next to the others. Nothing in this file
//! deletes, moves or replaces a world.
use crate::i18n::t;
use crate::model::{Instance, Kind, Library, now};
use crate::store::Document;
use crate::style::*;
use crate::{files, model, options, ping, platform, when};
use anyhow::{Context as _, Result, bail, ensure};
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tempfile::NamedTempFile;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const EXTENSION: &str = "mcworld";
const FILE_LIMIT: usize = 200_000;
const KEEP: std::ops::RangeInclusive<u32> = 1..=20;
const DEFAULT_KEEP: u32 = 5;

#[derive(Clone, Copy)]
struct Limits {
    entries: usize,
    total: u64,
    /// Expansion allowed beyond the first gibibyte.
    ratio: u64,
}

const LIMITS: Limits = Limits {
    entries: 100_000,
    total: 32 << 30,
    ratio: 200,
};

/// A `minecraftWorlds` folder. The scope names it without its full path.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    scope: String,
    dir: PathBuf,
}

#[derive(Clone, Debug)]
pub struct World {
    key: String,
    name: String,
    dir: PathBuf,
    size: u64,
    played_ms: u64,
    /// The last write anywhere in the folder.
    changed_ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Backup {
    file: String,
    world: String,
    name: String,
    created_ms: u64,
    size: u64,
    automatic: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Index {
    backups: Vec<Backup>,
}

/// World keys with the number of automatic backups to keep.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    automatic: BTreeMap<String, u32>,
}

pub enum Task {
    Backup { instance: String, world: World },
    Restore { instance: String, backup: Backup },
    Delete(Backup),
}

fn folder(root: &Path) -> PathBuf {
    root.join("backups")
}

fn index(root: &Path) -> Document<Index> {
    Document::open(folder(root).join("index.json"))
}

fn settings(root: &Path) -> Document<Settings> {
    Document::open(root.join("worlds.json"))
}

// ---------------------------------------------------------------- Locations

fn places(root: &Path, i: &Instance) -> Vec<Place> {
    if i.kind == Kind::Gdk {
        // Preview builds keep their data beside the regular game's.
        let preview = fs::read_to_string(i.dir(root).join("MicrosoftGame.Config"))
            .is_ok_and(|s| s.contains("MinecraftWindowsBeta"));
        return options::users(preview)
            .map(|dir| gdk_places(&dir, if preview { "preview" } else { "gdk" }))
            .unwrap_or_default();
    }
    std::env::var_os("LOCALAPPDATA")
        .and_then(|local| i.package_state(Path::new(&local)))
        .map(|state| Place {
            scope: i.id.clone(),
            dir: state.join("games/com.mojang/minecraftWorlds"),
        })
        .filter(|p| is_dir(&p.dir))
        .into_iter()
        .collect()
}

/// One folder per signed-in account, plus the shared one.
fn gdk_places(users: &Path, scope: &str) -> Vec<Place> {
    let mut list: Vec<_> = fs::read_dir(users)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|user| is_dir(&user.path()))
        .map(|user| Place {
            scope: format!("{scope}/{}", user.file_name().to_string_lossy()),
            dir: user.path().join("games/com.mojang/minecraftWorlds"),
        })
        .filter(|p| is_dir(&p.dir))
        .collect();
    list.sort_by(|a, b| a.scope.cmp(&b.scope));
    list
}

/// A real directory, not a link leading elsewhere.
fn is_dir(path: &Path) -> bool {
    files::regular(path).is_ok_and(|m| m.is_dir())
}

fn modified(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

fn read_world(place: &Place, dir: PathBuf) -> Option<World> {
    if !is_dir(&dir) {
        return None;
    }
    let level = files::regular(&dir.join("level.dat")).ok()?;
    let id = dir.file_name()?.to_string_lossy().into_owned();
    let (mut size, mut changed_ms) = (0, 0);
    // A folder that cannot be measured is still listed. Backing it up will
    // explain what is wrong.
    let _ = walk(&dir, &mut |_, meta| {
        size += meta.len();
        changed_ms = changed_ms.max(modified(meta));
        Ok(())
    });
    Some(World {
        key: format!("{}/{id}", place.scope),
        name: world_name(&dir).unwrap_or(id),
        played_ms: last_played(&dir).unwrap_or_else(|| modified(&level)),
        size,
        changed_ms,
        dir,
    })
}

fn world_name(dir: &Path) -> Option<String> {
    let mut text = Vec::new();
    File::open(dir.join("levelname.txt"))
        .ok()?
        .take(1024)
        .read_to_end(&mut text)
        .ok()?;
    let text = String::from_utf8_lossy(&text);
    let name: String = ping::spans(text.trim_start_matches('\u{feff}').lines().next()?)
        .into_iter()
        .map(|s| s.text)
        .collect();
    (!name.is_empty()).then_some(name)
}

/// `LastPlayed` in level.dat, a little-endian NBT document. The file date
/// changes when a world is copied, this value does not.
fn last_played(dir: &Path) -> Option<u64> {
    const TAG: &[u8] = b"\x04\x0a\x00LastPlayed";
    let mut data = Vec::new();
    File::open(dir.join("level.dat"))
        .ok()?
        .take(1 << 20)
        .read_to_end(&mut data)
        .ok()?;
    let at = data.windows(TAG.len()).position(|w| w == TAG)? + TAG.len();
    let seconds = i64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?);
    let ms = u64::try_from(seconds).ok()?.checked_mul(1000)?;
    // Minecraft is not older than 2009, nor played in the future.
    (1_230_768_000_000..now() + 86_400_000)
        .contains(&ms)
        .then_some(ms)
}

/// Every regular file under `dir` with its archive name. Links are refused.
fn walk(dir: &Path, visit: &mut dyn FnMut(Entry, &fs::Metadata) -> Result<()>) -> Result<()> {
    let mut count = 0;
    let mut todo = vec![(dir.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = todo.pop() {
        for item in fs::read_dir(&dir)? {
            let item = item?;
            count += 1;
            ensure!(
                count <= FILE_LIMIT,
                t(
                    "This folder contains too many files.",
                    "Ce dossier contient trop de fichiers."
                )
            );
            let name = item.file_name();
            let name = name.to_str().context(t(
                "A file name in this world cannot be read.",
                "Un nom de fichier de ce monde est illisible.",
            ))?;
            let path = item.path();
            let meta = files::regular(&path)?;
            let name = format!("{prefix}{name}");
            if meta.is_dir() {
                visit(
                    Entry {
                        path: path.clone(),
                        name: format!("{name}/"),
                    },
                    &meta,
                )?;
                todo.push((path, format!("{name}/")));
            } else {
                visit(Entry { path, name }, &meta)?;
            }
        }
    }
    Ok(())
}

struct Entry {
    path: PathBuf,
    name: String,
}

// ------------------------------------------------------------------- Backup

/// LevelDB rewrites several files together. A copy taken while the game has
/// the world open can be unusable, so it is never made. GDK games of one
/// Windows user share their worlds, including the one from the Store.
fn in_use(root: &Path, i: &Instance) -> Result<bool> {
    let processes = platform::processes()?;
    Ok(platform::pid(root, i, &processes).is_some()
        || (i.kind == Kind::Gdk && !processes.is_empty()))
}

fn closed(root: &Path, i: &Instance) -> Result<()> {
    ensure!(
        !in_use(root, i)?,
        t(
            "Minecraft is open. Close it first, so the backup is complete.",
            "Minecraft est ouvert. Ferme-le d’abord pour que la sauvegarde soit complète."
        )
    );
    Ok(())
}

/// Write the world into a temporary file of the backups folder. It becomes a
/// backup only when it is complete and the world has stayed closed.
fn archive(
    world: &Path,
    folder: &Path,
    progress: &mut dyn FnMut(u64),
    still_closed: &dyn Fn() -> Result<()>,
) -> Result<NamedTempFile> {
    fs::create_dir_all(folder)?;
    let tmp = tempfile::Builder::new()
        .prefix(".partial-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    let mut entries = Vec::new();
    walk(world, &mut |entry, meta| {
        entries.push((entry, meta.clone()));
        Ok(())
    })?;
    ensure!(
        entries.iter().any(|(e, _)| e.name == "level.dat"),
        t(
            "This world is missing its level.dat file.",
            "Il manque le fichier level.dat de ce monde."
        )
    );
    let mut zip = ZipWriter::new(BufWriter::new(tmp.as_file()));
    let mut done = 0;
    let mut buffer = vec![0; 256 * 1024];
    for (entry, meta) in &entries {
        let at = when::local(modified(meta));
        let (year, month, day) = at.day.civil();
        let mut options = SimpleFileOptions::default()
            .compression_level(Some(1))
            .large_file(meta.len() >= u32::MAX.into());
        if let Ok(time) = zip::DateTime::from_date_and_time(
            year as u16,
            month as u8,
            day as u8,
            at.hour,
            at.minute,
            at.second,
        ) {
            options = options.last_modified_time(time);
        }
        if meta.is_dir() {
            zip.add_directory(&entry.name, options)?;
            continue;
        }
        zip.start_file(&entry.name, options)?;
        let mut input = File::open(&entry.path).map_err(|e| unreadable(e, &entry.name))?;
        let mut size = 0;
        loop {
            let n = input
                .read(&mut buffer)
                .map_err(|e| unreadable(e, &entry.name))?;
            if n == 0 {
                break;
            }
            zip.write_all(&buffer[..n])?;
            size += n as u64;
            done += n as u64;
            progress(done);
        }
        ensure!(
            size == meta.len(),
            t(
                "This world changed during the backup. Close Minecraft and try again.",
                "Ce monde a changé pendant la sauvegarde. Ferme Minecraft et réessaie."
            )
        );
    }
    zip.finish()?.flush()?;
    tmp.as_file().sync_all()?;
    ensure!(
        ZipArchive::new(BufReader::new(File::open(tmp.path())?))?.len() == entries.len(),
        t(
            "The backup could not be verified.",
            "La sauvegarde n’a pas pu être vérifiée."
        )
    );
    still_closed()?;
    Ok(tmp)
}

fn unreadable(e: io::Error, name: &str) -> anyhow::Error {
    // Sharing and lock violations: another program has the file open.
    if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) {
        anyhow::anyhow!(t(
            "This world is open in another program. Close it and try again.",
            "Ce monde est ouvert dans un autre programme. Ferme-le et réessaie.",
        ))
    } else {
        anyhow::Error::new(e).context(crate::trf!(
            "Could not read {name}",
            "Lecture impossible de {name}"
        ))
    }
}

fn file_stem(name: &str) -> String {
    let text: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(60)
        .collect();
    let text = text.trim_matches([' ', '.']);
    if text.is_empty() {
        t("World", "Monde").into()
    } else {
        text.into()
    }
}

fn keep_as(tmp: NamedTempFile, folder: &Path, name: &str, time: u64) -> Result<String> {
    let stem = format!("{} {}", file_stem(name), when::stamp(time));
    let mut tmp = tmp;
    for n in 1..100 {
        let file = if n == 1 {
            format!("{stem}.{EXTENSION}")
        } else {
            format!("{stem} ({n}).{EXTENSION}")
        };
        match tmp.persist_noclobber(folder.join(&file)) {
            Ok(_) => return Ok(file),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => tmp = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }
    bail!(t(
        "Too many backups have the same name.",
        "Trop de sauvegardes portent le même nom."
    ))
}

fn back_up(
    root: &Path,
    world: &World,
    automatic: bool,
    progress: &dyn Fn(String),
    still_closed: &dyn Fn() -> Result<()>,
) -> Result<Backup> {
    let folder = folder(root);
    files::managed(&folder)?;
    let mut index = index(root);
    // Refuse before writing gigabytes that could not be recorded.
    index.save()?;
    let mut shown = None;
    let tmp = archive(
        &world.dir,
        &folder,
        &mut |done| {
            let percent = (done * 100).checked_div(world.size).unwrap_or(0).min(100);
            if shown != Some(percent) {
                shown = Some(percent);
                progress(crate::trf!(
                    "Backing up {}   ·   {percent}%",
                    "Sauvegarde de {}   ·   {percent} %",
                    world.name
                ));
            }
        },
        still_closed,
    )?;
    let created_ms = now();
    let size = tmp.as_file().metadata()?.len();
    let file = keep_as(tmp, &folder, &world.name, created_ms)?;
    let backup = Backup {
        file,
        world: world.key.clone(),
        name: world.name.clone(),
        created_ms,
        size,
        automatic,
    };
    index.commit(|i| {
        // The name was free, so an entry that still has it lost its file. Left
        // there, it would get the new file deleted in its place.
        i.backups.retain(|b| b.file != backup.file);
        i.backups.push(backup.clone());
        Ok(())
    })?;
    Ok(backup)
}

/// Delete the oldest automatic backups of one world. A file that Velyx did
/// not write, or that has changed since, is left alone. One the player deleted
/// does not count among those to keep.
fn prune(root: &Path, key: &str, keep: u32) -> Result<()> {
    let mut index = index(root);
    let mut list = Vec::new();
    let mut gone = HashSet::new();
    // The latest first, so it also wins over another one of the same instant.
    for b in index.data.backups.iter().rev() {
        if b.automatic
            && b.world == key
            && let Ok(path) = path_of(root, b)
        {
            if path.try_exists()? {
                list.push(b.clone());
            } else {
                gone.insert(b.file.clone());
            }
        }
    }
    list.sort_by_key(|b| std::cmp::Reverse(b.created_ms));
    let old = list.split_off(
        list.len()
            .min(keep.clamp(*KEEP.start(), *KEEP.end()) as usize),
    );
    for backup in old {
        if remove(root, &backup)? {
            gone.insert(backup.file);
        }
    }
    if !gone.is_empty() {
        index.commit(|i| {
            i.backups.retain(|b| !gone.contains(&b.file));
            Ok(())
        })?;
    }
    Ok(())
}

/// True when this backup is no longer on the disk.
fn remove(root: &Path, backup: &Backup) -> Result<bool> {
    let path = path_of(root, backup)?;
    match files::regular(&path) {
        Ok(meta) if meta.is_file() && meta.len() == backup.size => {
            fs::remove_file(&path)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(_) => Ok(!path.try_exists()?),
    }
}

/// Names come from a file the player can edit. They never leave the folder.
fn path_of(root: &Path, backup: &Backup) -> Result<PathBuf> {
    let suffix = format!(".{EXTENSION}");
    ensure!(
        component(&backup.file) && backup.file.to_lowercase().ends_with(&suffix),
        t("Unknown backup.", "Sauvegarde inconnue.")
    );
    Ok(folder(root).join(&backup.file))
}

// ------------------------------------------------------------------ Restore

/// A plain file or folder name on every version of Windows.
fn component(name: &str) -> bool {
    let base = name.split('.').next().unwrap_or_default().trim_end();
    let device = |s: &str| {
        ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
            .iter()
            .any(|d| s.eq_ignore_ascii_case(d))
            || s.get(..3)
                .is_some_and(|p| p.eq_ignore_ascii_case("COM") || p.eq_ignore_ascii_case("LPT"))
                && s.get(3..).is_some_and(|r| {
                    let mut c = r.chars();
                    c.next().is_some_and(|c| c.is_numeric()) && c.next().is_none()
                })
    };
    !name.is_empty()
        && name.chars().count() <= 200
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !device(base)
}

struct Plan {
    /// Archive position and path inside the new world. Folders have no position.
    files: Vec<(usize, Vec<String>)>,
    folders: Vec<Vec<String>>,
    size: u64,
}

fn refuse<T>(text: &str) -> Result<T> {
    bail!("{text}")
}

/// Check every name and size before anything is written.
fn plan(zip: &mut ZipArchive<BufReader<File>>, archive: u64, limits: Limits) -> Result<Plan> {
    let unsafe_file = || {
        t(
            "This file isn’t a safe Minecraft world. Nothing was restored.",
            "Ce fichier n’est pas un monde Minecraft sûr. Rien n’a été restauré.",
        )
    };
    let too_large = || {
        t(
            "This backup is too large to restore.",
            "Cette sauvegarde est trop volumineuse pour être restaurée.",
        )
    };
    ensure!(zip.len() <= limits.entries, too_large());
    let allowed = limits
        .total
        .min((1 << 30) + archive.saturating_mul(limits.ratio));
    let mut names = HashSet::new();
    let mut plan = Plan {
        files: Vec::new(),
        folders: Vec::new(),
        size: 0,
    };
    let mut root: Option<Vec<String>> = None;
    for n in 0..zip.len() {
        let file = zip.by_index_raw(n)?;
        let kind = file.unix_mode().unwrap_or(0) & 0o170_000;
        ensure!(
            !file.is_symlink() && matches!(kind, 0 | 0o040_000 | 0o100_000) && !file.encrypted(),
            unsafe_file()
        );
        let name = std::str::from_utf8(file.name_raw())
            .ok()
            .context(unsafe_file())?
            .replace('\\', "/");
        let folder = name.ends_with('/');
        let parts: Vec<_> = name
            .strip_suffix('/')
            .unwrap_or(&name)
            .split('/')
            .map(str::to_owned)
            .collect();
        ensure!(
            parts.len() <= 16
                && name.chars().count() <= 400
                && parts.iter().all(|p| component(p))
                && names.insert(name.to_lowercase()),
            unsafe_file()
        );
        if folder {
            plan.folders.push(parts);
            continue;
        }
        plan.size = plan.size.saturating_add(file.size());
        ensure!(plan.size <= allowed, too_large());
        // Archives made by hand often contain the world's folder itself.
        if parts.last().is_some_and(|p| p == "level.dat")
            && root.as_ref().is_none_or(|r| parts.len() - 1 < r.len())
        {
            root = Some(parts[..parts.len() - 1].to_vec());
        }
        plan.files.push((n, parts));
    }
    let Some(root) = root.filter(|r| r.len() <= 1) else {
        return refuse(t(
            "This file doesn’t contain a Minecraft world.",
            "Ce fichier ne contient pas de monde Minecraft.",
        ));
    };
    if let Some(top) = root.first() {
        let inside = |parts: Vec<String>| {
            (parts.first() == Some(top) && parts.len() > 1).then(|| parts[1..].to_vec())
        };
        plan.files = plan
            .files
            .into_iter()
            .filter_map(|(n, p)| inside(p).map(|p| (n, p)))
            .collect();
        plan.folders = plan.folders.into_iter().filter_map(inside).collect();
    }
    Ok(plan)
}

/// Unpack a backup as an additional world. The new folder appears under
/// `worlds` in one step, once it is complete.
fn restore(
    file: &Path,
    worlds: &Path,
    limits: Limits,
    progress: &mut dyn FnMut(u64),
) -> Result<String> {
    ensure!(
        files::regular(file)?.is_file() && is_dir(worlds),
        t("File not found.", "Fichier introuvable.")
    );
    let input = File::open(file)?;
    let length = input.metadata()?.len();
    let mut zip = ZipArchive::new(BufReader::new(input)).context(t(
        "This backup is damaged",
        "Cette sauvegarde est endommagée",
    ))?;
    let plan = plan(&mut zip, length, limits)?;
    // Beside `minecraftWorlds`: same disk and permissions, invisible in game.
    let stage = tempfile::Builder::new()
        .prefix(".velyx-restore-")
        .tempdir_in(
            worlds
                .parent()
                .context(t("Parent folder not found", "Dossier parent absent"))?,
        )?;
    let inside = |parts: &[String]| {
        parts
            .iter()
            .fold(stage.path().to_path_buf(), |p, n| p.join(n))
    };
    for parts in &plan.folders {
        fs::create_dir_all(inside(parts))?;
    }
    let mut left = plan.size;
    for (n, parts) in &plan.files {
        let path = inside(parts);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let entry = zip.by_index(*n)?;
        let mut output = File::options().write(true).create_new(true).open(&path)?;
        // The declared sizes were checked. The real ones cannot exceed them.
        let written = io::copy(&mut entry.take(left + 1), &mut output).context(t(
            "This backup is damaged",
            "Cette sauvegarde est endommagée",
        ))?;
        ensure!(
            written <= left,
            t(
                "This backup is damaged.",
                "Cette sauvegarde est endommagée."
            )
        );
        left -= written;
        progress(plan.size - left);
    }
    let source = world_name(stage.path())
        .or_else(|| Some(file.file_stem()?.to_string_lossy().into_owned()))
        .unwrap_or_else(|| t("World", "Monde").into());
    let taken: HashSet<_> = fs::read_dir(worlds)?
        .flatten()
        .filter_map(|e| world_name(&e.path()))
        .map(|n| n.to_lowercase())
        .collect();
    let name = (1..)
        .map(|n| match n {
            1 => crate::trf!("{source} (copy)", "{source} (copie)"),
            n => crate::trf!("{source} (copy {n})", "{source} (copie {n})"),
        })
        .find(|n| !taken.contains(&n.to_lowercase()))
        .unwrap_or_default();
    model::write(&stage.path().join("levelname.txt"), name.as_bytes())?;
    let target = loop {
        let mut id = [0; 6];
        getrandom::fill(&mut id).context(t(
            "Could not choose a folder name",
            "Impossible de choisir un nom de dossier",
        ))?;
        let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
        let target = worlds.join(format!("velyx-{id}"));
        if target.symlink_metadata().is_err() {
            break target;
        }
    };
    fs::rename(stage.path(), target)?;
    Ok(name)
}

// --------------------------------------------------------------------- Jobs

fn instance<'a>(lib: &'a Library, id: &str) -> Result<&'a Instance> {
    lib.instances
        .iter()
        .find(|i| i.id == id)
        .context(t("Unknown instance", "Instance inconnue"))
}

pub fn run(root: &Path, lib: &Library, task: Task, progress: impl Fn(String)) -> Result<String> {
    match task {
        Task::Backup {
            instance: id,
            world,
        } => {
            let i = instance(lib, &id)?;
            closed(root, i)?;
            let backup = back_up(root, &world, false, &progress, &|| closed(root, i))?;
            Ok(crate::trf!(
                "{} is backed up   ·   {}",
                "{} est sauvegardé   ·   {}",
                world.name,
                when::size(backup.size)
            ))
        }
        Task::Restore {
            instance: id,
            backup,
        } => {
            let places = places(root, instance(lib, &id)?);
            let scope = backup.world.rsplit_once('/').map_or("", |(s, _)| s);
            let place = places
                .iter()
                .find(|p| p.scope == scope)
                .or_else(|| {
                    // Otherwise the account that played last on this computer.
                    places.iter().max_by_key(|p| {
                        fs::read_dir(&p.dir)
                            .into_iter()
                            .flatten()
                            .flatten()
                            .filter_map(|e| last_played(&e.path()))
                            .max()
                    })
                })
                .context(t(
                    "Open this instance once before restoring a world.",
                    "Ouvre cette instance une première fois avant de restaurer un monde.",
                ))?;
            let mut shown = None;
            let name = restore(&path_of(root, &backup)?, &place.dir, LIMITS, &mut |done| {
                let mib = done >> 20;
                if shown != Some(mib) {
                    shown = Some(mib);
                    progress(crate::trf!(
                        "Restoring {}   ·   {}",
                        "Restauration de {}   ·   {}",
                        backup.name,
                        when::size(done)
                    ));
                }
            })?;
            Ok(crate::trf!(
                "“{name}” is ready next to your other worlds. The original hasn’t changed.",
                "« {name} » est prêt à côté de tes autres mondes. L’original n’a pas changé."
            ))
        }
        Task::Delete(backup) => {
            let mut index = index(root);
            ensure!(
                index.data.backups.contains(&backup),
                t("Unknown backup.", "Sauvegarde inconnue.")
            );
            ensure!(
                remove(root, &backup)?,
                t(
                    "This file changed since Velyx wrote it. Delete it from its folder if you no longer need it.",
                    "Ce fichier a changé depuis son écriture par Velyx. Supprime-le depuis son dossier si tu n’en as plus besoin."
                )
            );
            index.commit(|i| {
                i.backups.retain(|b| b.file != backup.file);
                Ok(())
            })?;
            Ok(t("Backup deleted.", "Sauvegarde supprimée.").into())
        }
    }
}

/// The automatic backups the player asked for. A failure is reported without
/// preventing the game from starting.
pub fn before_launch(
    root: &Path,
    lib: &Library,
    ids: &[String],
    progress: impl Fn(String),
) -> Vec<String> {
    let settings = settings(root);
    if settings.data.automatic.is_empty() {
        return Vec::new();
    }
    let mut notes = Vec::new();
    let mut seen = HashSet::new();
    for i in lib.instances.iter().filter(|i| ids.contains(&i.id)) {
        let wanted: Vec<_> = places(root, i)
            .iter()
            .flat_map(|p| {
                fs::read_dir(&p.dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| {
                        let key = format!("{}/{}", p.scope, e.file_name().to_string_lossy());
                        settings.data.automatic.contains_key(&key)
                    })
                    .filter_map(|e| read_world(p, e.path()))
                    .collect::<Vec<_>>()
            })
            .filter(|w| seen.insert(w.key.clone()))
            .collect();
        for world in wanted {
            if let Err(e) = automatic(root, i, &world, &settings.data, &progress) {
                notes.push(crate::trf!(
                    "{} was not backed up. {e:#}",
                    "{} n’a pas été sauvegardé. {e:#}",
                    world.name
                ));
            }
        }
    }
    notes
}

fn automatic(
    root: &Path,
    i: &Instance,
    world: &World,
    settings: &Settings,
    progress: &dyn Fn(String),
) -> Result<()> {
    if up_to_date(world, &index(root).data.backups, root) {
        return Ok(());
    }
    closed(root, i)?;
    back_up(root, world, true, progress, &|| closed(root, i))?;
    let keep = settings.automatic.get(&world.key).copied();
    prune(root, &world.key, keep.unwrap_or(DEFAULT_KEEP))
}

/// Nothing was written in the world since a backup that still exists.
fn up_to_date(world: &World, backups: &[Backup], root: &Path) -> bool {
    backups.iter().any(|b| {
        b.world == world.key
            && b.created_ms >= world.changed_ms
            && path_of(root, b).is_ok_and(|p| p.is_file())
    })
}

// --------------------------------------------------------------------- Page

struct Listing {
    /// None when only the backups were read.
    instance: Option<String>,
    reachable: bool,
    running: bool,
    worlds: Vec<World>,
    /// Newest first. The key is empty for files Velyx did not write.
    backups: Vec<Backup>,
    notice: Option<String>,
}

fn scan(root: &Path, i: Option<&Instance>) -> Listing {
    let places = i.map(|i| places(root, i)).unwrap_or_default();
    let mut worlds: Vec<_> = places
        .iter()
        .flat_map(|p| {
            fs::read_dir(&p.dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| read_world(p, e.path()))
                .collect::<Vec<_>>()
        })
        .collect();
    worlds.sort_by(|a, b| b.played_ms.cmp(&a.played_ms).then(a.name.cmp(&b.name)));
    let (backups, notice) = backups(root);
    Listing {
        instance: i.map(|i| i.id.clone()),
        reachable: !places.is_empty(),
        running: i.is_some_and(|i| in_use(root, i).unwrap_or(false)),
        worlds,
        backups,
        notice,
    }
}

fn backups(root: &Path) -> (Vec<Backup>, Option<String>) {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder(root)).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let row = Backup {
            file: name.clone(),
            ..Default::default()
        };
        if path_of(root, &row).is_ok()
            && let Ok(meta) = files::regular(&entry.path())
            && meta.is_file()
        {
            found.insert(name, meta);
        }
    }
    let index = index(root);
    let mut list: Vec<_> = index
        .data
        .backups
        .iter()
        .filter_map(|b| {
            let meta = found.remove(&b.file)?;
            Some(Backup {
                size: meta.len(),
                ..b.clone()
            })
        })
        .collect();
    list.extend(found.into_iter().map(|(file, meta)| {
        Backup {
            name: Path::new(&file)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            file,
            created_ms: modified(&meta),
            size: meta.len(),
            ..Default::default()
        }
    }));
    list.sort_by_key(|b| std::cmp::Reverse(b.created_ms));
    (list, index.notice)
}

pub enum Event {
    Run(Task),
    Status(Result<String>),
    Create,
}

pub struct Worlds {
    root: PathBuf,
    settings: Document<Settings>,
    instance: String,
    listing: Option<Listing>,
    task: Option<Receiver<Listing>>,
    stale: bool,
    scanned: Instant,
    open: Option<String>,
    confirm: Option<String>,
}

impl Worlds {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            settings: settings(root),
            instance: String::new(),
            listing: None,
            task: None,
            stale: true,
            scanned: Instant::now(),
            open: None,
            confirm: None,
        }
    }

    /// Read the disk again the next time the page needs it.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Name and date of the last backup, whatever the instance.
    pub fn latest(&self) -> Option<(&str, u64)> {
        let b = self.listing.as_ref()?.backups.first()?;
        Some((&b.name, b.created_ms))
    }

    fn chosen<'a>(&self, lib: &'a Library) -> Option<&'a Instance> {
        let live = || lib.instances.iter().filter(|i| !i.archived);
        live()
            .find(|i| i.id == self.instance)
            .or_else(|| live().max_by_key(|i| i.last_played_ms))
    }

    /// `worlds` is false on the home page, which only shows the last backup.
    pub fn tick(&mut self, ctx: &Context, lib: &Library, worlds: bool) {
        if let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(listing) => {
                    self.listing = Some(listing);
                    self.task = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.task = None,
            }
        }
        let wanted = self.chosen(lib).filter(|_| worlds).cloned();
        let known = self.listing.as_ref().and_then(|l| l.instance.as_ref());
        let other = worlds && known != wanted.as_ref().map(|i| &i.id);
        // The Store's game can be closed without Velyx being told.
        let running = worlds && self.listing.as_ref().is_some_and(|l| l.running);
        let waited = running && self.scanned.elapsed() >= Duration::from_secs(5);
        if !(self.stale || other || waited) {
            return;
        }
        self.stale = false;
        self.scanned = Instant::now();
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        let (root, ctx) = (self.root.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(scan(&root, wanted.as_ref()));
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ui: &mut Ui, lib: &Library, playing: bool) -> Option<Event> {
        let mut event = None;
        let live: Vec<_> = lib.instances.iter().filter(|i| !i.archived).collect();
        let chosen = self.chosen(lib).cloned();
        ui.horizontal(|ui| {
            ui.heading(t("Worlds", "Mondes"));
            if live.len() > 1
                && let Some(i) = &chosen
            {
                let mut id = i.id.clone();
                let layout = Layout::left_to_right(Align::Center);
                ui.allocate_ui_with_layout(vec2(200., 31.), layout, |ui| {
                    ComboBox::from_id_salt("world-instance")
                        .width(200.)
                        .wrap_mode(TextWrapMode::Truncate)
                        .selected_text(&i.name)
                        .show_ui(ui, |ui| {
                            for i in &live {
                                ui.selectable_value(&mut id, i.id.clone(), &i.name);
                            }
                        });
                });
                if id != i.id {
                    self.instance = id;
                    self.open = None;
                    self.confirm = None;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(t("Backups folder", "Dossier des sauvegardes"))
                    .clicked()
                {
                    event = Some(Event::Status(open_folder(&folder(&self.root), true)));
                }
                if self.task.is_some() {
                    ui.add_sized([31., 31.], Spinner::new().size(18.));
                } else if ui.button(t("Refresh", "Actualiser")).clicked() {
                    self.stale = true;
                }
            });
        });
        for notice in [
            self.settings.notice.take(),
            self.listing.as_mut().and_then(|l| l.notice.take()),
        ]
        .into_iter()
        .flatten()
        {
            event = Some(Event::Status(Err(anyhow::anyhow!(notice))));
        }
        let Some(instance) = chosen else {
            blank(
                ui,
                Glyph::Worlds,
                t("No worlds yet", "Aucun monde pour l’instant"),
                t(
                    "Your worlds appear here once you have an instance.",
                    "Tes mondes apparaîtront ici dès que tu auras une instance.",
                ),
            );
            ui.add_space(8.);
            ui.vertical_centered(|ui| {
                if primary(ui, t("Create an instance", "Créer une instance")).clicked() {
                    event = Some(Event::Create);
                }
            });
            return event;
        };
        let shared =
            instance.kind == Kind::Gdk && live.iter().filter(|i| i.kind == Kind::Gdk).count() > 1;
        ui.label(dim(
            ui,
            if shared {
                t(
                    "Your Xbox (GDK) instances share these worlds.",
                    "Ces mondes sont communs à tes instances Xbox (GDK).",
                )
            } else {
                t(
                    "Keep a copy of your worlds and get it back when you need it.",
                    "Garde une copie de tes mondes et retrouve-la quand tu en as besoin.",
                )
            },
        ));
        ui.add_space(2.);
        let Some(listing) = self
            .listing
            .take()
            .filter(|l| l.instance.as_ref() == Some(&instance.id))
        else {
            return event;
        };
        let running = playing || listing.running;
        ScrollArea::vertical().id_salt("worlds").show(ui, |ui| {
            if running && !listing.worlds.is_empty() {
                ui.colored_label(
                    colors(ui).warn,
                    t(
                        "Minecraft is open. Close it to back up a world: a copy made now could be incomplete.",
                        "Minecraft est ouvert. Ferme-le pour sauvegarder un monde : une copie faite maintenant pourrait être incomplète.",
                    ),
                );
            }
            if listing.worlds.is_empty() {
                nothing(ui, listing.reachable);
            }
            for world in &listing.worlds {
                ui.push_id(&world.key, |ui| {
                    self.card(ui, &instance, world, &listing, running, &mut event);
                });
            }
            let other: Vec<_> = listing
                .backups
                .iter()
                .filter(|b| !listing.worlds.iter().any(|w| w.key == b.world))
                .collect();
            if !other.is_empty() {
                ui.add_space(6.);
                ui.strong(t("Other backups", "Autres sauvegardes"));
                ui.label(
                    dim(
                        ui,
                        t(
                            "Worlds deleted from the game or saved from another instance.",
                            "Des mondes supprimés du jeu ou venant d’une autre instance.",
                        ),
                    )
                    .small(),
                );
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for backup in other {
                        self.backup(ui, &instance, backup, true, listing.reachable, &mut event);
                    }
                });
            }
            ui.add_space(8.);
        });
        // A scan that finished meanwhile is more recent than this one.
        self.listing.get_or_insert(listing);
        event
    }

    fn card(
        &mut self,
        ui: &mut Ui,
        instance: &Instance,
        world: &World,
        listing: &Listing,
        running: bool,
        event: &mut Option<Event>,
    ) {
        let backups: Vec<_> = listing
            .backups
            .iter()
            .filter(|b| b.world == world.key)
            .collect();
        let safe = backups.iter().any(|b| b.created_ms >= world.changed_ms);
        let open = self.open.as_ref() == Some(&world.key);
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                world_tile(ui, &world.key);
                ui.add_space(3.);
                let w = (ui.available_width() - 316.).max(120.);
                ui.allocate_ui_with_layout(vec2(w, 50.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 5.;
                    ui.add(Label::new(RichText::new(&world.name).strong().size(18.)).truncate())
                        .on_hover_text(&world.name);
                    let info = crate::trf!(
                        "Played {}   ·   {}",
                        "Joué {}   ·   {}",
                        when::describe(world.played_ms),
                        when::size(world.size)
                    );
                    ui.add(Label::new(dim(ui, &info).size(13.)).truncate())
                        .on_hover_text(info);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button(RichText::new("•••").size(11.), |ui| {
                        ui.set_min_width(170.);
                        if ui.button(t("Open folder", "Ouvrir le dossier")).clicked() {
                            *event = Some(Event::Status(open_folder(&world.dir, false)));
                            ui.close_menu();
                        }
                    })
                    .response
                    .on_hover_text(t("More options", "Plus d’options"));
                    let label = t("Back up", "Sauvegarder");
                    let clicked = ui
                        .add_enabled_ui(!running, |ui| {
                            let r = if safe {
                                ui.add(Button::new(label).min_size(vec2(0., 38.)))
                                    .on_hover_text(t(
                                        "Already backed up since the last change",
                                        "Déjà sauvegardé depuis le dernier changement",
                                    ))
                            } else {
                                primary(ui, label)
                            };
                            r.on_disabled_hover_text(t(
                                "Close Minecraft first",
                                "Ferme d’abord Minecraft",
                            ))
                            .clicked()
                        })
                        .inner;
                    if clicked {
                        *event = Some(Event::Run(Task::Backup {
                            instance: instance.id.clone(),
                            world: world.clone(),
                        }));
                    }
                    let label = match backups.len() {
                        0 => t("Options", "Options").to_owned(),
                        1 => t("1 backup", "1 sauvegarde").into(),
                        n => crate::trf!("{n} backups", "{n} sauvegardes"),
                    };
                    let mut more = Button::new(label);
                    if open {
                        more = more.fill(colors(ui).selected);
                    }
                    if ui.add(more).clicked() {
                        self.open = (!open).then(|| world.key.clone());
                        self.confirm = None;
                    }
                });
            });
            if !open {
                return;
            }
            ui.separator();
            self.automatic(ui, world, event);
            for backup in backups {
                self.backup(ui, instance, backup, false, true, event);
            }
        });
    }

    fn automatic(&mut self, ui: &mut Ui, world: &World, event: &mut Option<Event>) {
        let current = self.settings.data.automatic.get(&world.key).copied();
        let mut on = current.is_some();
        let mut keep = current.unwrap_or(DEFAULT_KEEP);
        ui.horizontal(|ui| {
            let label = t("Back up before each launch", "Sauvegarder avant chaque lancement");
            toggle(ui, &mut on, label);
            ui.label(label).on_hover_text(t(
                "Skipped when the world has not changed since its last backup.",
                "Ignoré si le monde n’a pas changé depuis sa dernière sauvegarde.",
            ));
            if on {
                ComboBox::from_id_salt("keep")
                    .width(150.)
                    .selected_text(kept(keep))
                    .show_ui(ui, |ui| {
                        for n in [1, 3, 5, 10, 20] {
                            ui.selectable_value(&mut keep, n, kept(n));
                        }
                    })
                    .response
                    .on_hover_text(t(
                        "Only automatic backups are replaced. The ones you make stay.",
                        "Seules les sauvegardes automatiques sont remplacées. Celles que tu fais restent.",
                    ));
            }
        });
        let wanted = on.then_some(keep);
        if wanted != current {
            let result = self.settings.commit(|s| {
                match wanted {
                    Some(n) => s.automatic.insert(world.key.clone(), n),
                    None => s.automatic.remove(&world.key),
                };
                Ok(())
            });
            if let Err(e) = result {
                *event = Some(Event::Status(Err(e)));
            }
        }
    }

    fn backup(
        &mut self,
        ui: &mut Ui,
        instance: &Instance,
        backup: &Backup,
        named: bool,
        restorable: bool,
        event: &mut Option<Event>,
    ) {
        ui.push_id(&backup.file, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 330.).max(120.);
                ui.allocate_ui_with_layout(
                    vec2(w, 31.),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_width(w);
                        let mut text = when::describe(backup.created_ms);
                        text = if named {
                            format!("{}   ·   {text}", backup.name)
                        } else {
                            capital(&text)
                        };
                        text.push_str("   ·   ");
                        text.push_str(&when::size(backup.size));
                        if backup.automatic {
                            text.push_str(t("   ·   automatic", "   ·   automatique"));
                        }
                        ui.add(Label::new(&text).truncate()).on_hover_text(&text);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !backup.world.is_empty() {
                        let sure = self.confirm.as_ref() == Some(&backup.file);
                        let label = if sure {
                            RichText::new(t("Confirm deletion", "Confirmer")).color(colors(ui).warn)
                        } else {
                            RichText::new(t("Delete", "Supprimer"))
                        };
                        if ui.button(label).clicked() {
                            if sure {
                                self.confirm = None;
                                *event = Some(Event::Run(Task::Delete(backup.clone())));
                            } else {
                                self.confirm = Some(backup.file.clone());
                            }
                        }
                    }
                    if ui
                        .add_enabled(
                            restorable,
                            Button::new(t("Restore as a copy", "Restaurer en copie")),
                        )
                        .on_hover_text(t(
                            "Adds a new world. Your current worlds don’t change.",
                            "Ajoute un nouveau monde. Tes mondes actuels ne changent pas.",
                        ))
                        .clicked()
                    {
                        *event = Some(Event::Run(Task::Restore {
                            instance: instance.id.clone(),
                            backup: backup.clone(),
                        }));
                    }
                });
            });
        });
    }
}

fn kept(n: u32) -> String {
    match n {
        1 => t("Keep the last one", "Garder la dernière").into(),
        n => crate::trf!("Keep the last {n}", "Garder les {n} dernières"),
    }
}

pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

fn nothing(ui: &mut Ui, reachable: bool) {
    blank(
        ui,
        Glyph::Worlds,
        t("No worlds yet", "Aucun monde pour l’instant"),
        if reachable {
            t(
                "Create a world in the game. It will appear here with its backups.",
                "Crée un monde dans le jeu. Il apparaîtra ici avec ses sauvegardes.",
            )
        } else {
            t(
                "Open this instance once, then create a world. It will appear here.",
                "Ouvre cette instance une première fois, puis crée un monde. Il apparaîtra ici.",
            )
        },
    );
}

fn open_folder(path: &Path, create: bool) -> Result<String> {
    if create {
        fs::create_dir_all(path)?;
    }
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()?;
    Ok(t("Folder opened.", "Dossier ouvert.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(seconds: i64) -> Vec<u8> {
        let mut data = b"\x0a\0\0\0\x20\0\0\0\x0a\0\0\x04\x0a\0LastPlayed".to_vec();
        data.extend(seconds.to_le_bytes());
        data.push(0);
        data
    }

    fn make_world(worlds: &Path, id: &str, name: &str) -> World {
        let dir = worlds.join(id);
        fs::create_dir_all(dir.join("db/lost")).unwrap();
        fs::write(dir.join("level.dat"), level(1_700_000_000)).unwrap();
        fs::write(dir.join("levelname.txt"), name).unwrap();
        fs::write(dir.join("db/000003.log"), vec![7; 300_000]).unwrap();
        fs::write(dir.join("db/CURRENT"), "MANIFEST-000002\n").unwrap();
        let place = Place {
            scope: "gdk/1".into(),
            dir: worlds.into(),
        };
        read_world(&place, dir).unwrap()
    }

    /// Names, contents and dates of everything under a folder.
    fn snapshot(dir: &Path) -> BTreeMap<String, (u64, Vec<u8>)> {
        let mut all = BTreeMap::new();
        walk(dir, &mut |entry, meta| {
            let data = if meta.is_dir() {
                Vec::new()
            } else {
                fs::read(&entry.path)?
            };
            all.insert(entry.name, (modified(meta), data));
            Ok(())
        })
        .unwrap();
        all
    }

    fn contents(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        snapshot(dir).into_iter().map(|(k, v)| (k, v.1)).collect()
    }

    fn save(root: &Path, world: &World, automatic: bool) -> Backup {
        back_up(root, world, automatic, &|_| {}, &|| Ok(())).unwrap()
    }

    fn folders(dir: &Path) -> usize {
        fs::read_dir(dir).unwrap().count()
    }

    fn zipped(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, data) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn a_restored_world_is_an_identical_addition() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("game/minecraftWorlds");
        let root = temp.path().join("velyx");
        let world = make_world(&worlds, "abc=", "§aMon monde / été");
        assert_eq!(world.name, "Mon monde / été");
        assert_eq!(world.played_ms, 1_700_000_000_000);
        let before = snapshot(&worlds);

        let first = save(&root, &world, false);
        let second = save(&root, &world, false);
        assert_ne!(first.file, second.file);
        assert!(first.file.starts_with("Mon monde _ été ") && first.file.ends_with(".mcworld"));
        assert_eq!(index(&root).data.backups, [first.clone(), second]);
        assert_eq!(snapshot(&worlds), before, "a backup only reads the world");

        let file = path_of(&root, &first).unwrap();
        let names: Vec<_> = (0..2)
            .map(|_| restore(&file, &worlds, LIMITS, &mut |_| {}).unwrap())
            .collect();
        assert_ne!(names[0], names[1]);
        assert!(names.iter().all(|n| n.starts_with("Mon monde / été (cop")));
        assert_eq!(folders(&worlds), 3);
        assert_eq!(folders(worlds.parent().unwrap()), 1, "no temporary folder");
        let after = snapshot(&worlds);
        assert!(before.iter().all(|(name, file)| {
            // The parent folder is the only one whose date may change.
            after.get(name) == Some(file)
        }));
        let mut original = contents(&worlds.join("abc="));
        original.remove("levelname.txt");
        for entry in fs::read_dir(&worlds).unwrap().flatten() {
            let mut copy = contents(&entry.path());
            copy.remove("levelname.txt");
            assert_eq!(copy, original);
        }
    }

    #[test]
    fn a_world_in_its_own_folder_is_understood() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("game/minecraftWorlds");
        fs::create_dir_all(&worlds).unwrap();
        let file = temp.path().join("Shared.mcworld");
        zipped(
            &file,
            &[
                ("Shared/level.dat", b"x"),
                ("Shared\\db\\CURRENT", b"y"),
                ("read me.txt", b"not part of the world"),
            ],
        );
        restore(&file, &worlds, LIMITS, &mut |_| {}).unwrap();
        let dir = fs::read_dir(&worlds).unwrap().next().unwrap().unwrap();
        let names: Vec<_> = contents(&dir.path()).into_keys().collect();
        assert_eq!(names, ["db/", "db/CURRENT", "level.dat", "levelname.txt"]);
        assert!(world_name(&dir.path()).unwrap().starts_with("Shared (cop"));
    }

    #[test]
    fn hostile_or_damaged_archives_leave_nothing_behind() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let worlds = game.join("minecraftWorlds");
        make_world(&worlds, "mine", "Mine");
        let before = snapshot(temp.path().join("game").as_path());
        let file = temp.path().join("test.mcworld");
        let refused = |why: &str, limits: Limits| {
            assert!(
                restore(&file, &worlds, limits, &mut |_| {}).is_err(),
                "{why}"
            );
            assert_eq!(snapshot(&game), before, "{why}");
            assert!(!temp.path().join("evil.txt").exists(), "{why}");
        };
        for name in [
            "../evil.txt",
            "../../evil.txt",
            "db/../../evil.txt",
            "..\\..\\evil.txt",
            "/evil.txt",
            "C:/evil.txt",
            "db//evil.txt",
            "./evil.txt",
            "db/evil.txt:stream",
            "db/CON",
            "db/com1.txt",
            "db/evil.txt.",
            "db/evil\n.txt",
            // One file on Windows, two in the archive.
            "LEVEL.DAT",
        ] {
            zipped(&file, &[("level.dat", b"x"), (name, b"evil")]);
            refused(name, LIMITS);
        }

        let mut zip = ZipWriter::new(File::create(&file).unwrap());
        let options = SimpleFileOptions::default();
        zip.start_file("level.dat", options).unwrap();
        zip.add_symlink("db", temp.path().to_str().unwrap(), options)
            .unwrap();
        zip.finish().unwrap();
        refused("a link", LIMITS);

        zipped(&file, &[("notes.txt", b"x")]);
        refused("no world inside", LIMITS);
        zipped(&file, &[("a/b/level.dat", b"x")]);
        refused("a world hidden too deep", LIMITS);
        // A file and a folder cannot share a name.
        zipped(&file, &[("level.dat", b"x"), ("db", b"x"), ("db/a", b"x")]);
        refused("conflicting names", LIMITS);

        zipped(&file, &[("level.dat", b"x"), ("db/a", &[0; 5000])]);
        let entries = Limits {
            entries: 1,
            ..LIMITS
        };
        refused("too many files", entries);
        let total = Limits {
            total: 5000,
            ..LIMITS
        };
        refused("too large", total);

        // The size announced for db/a is smaller than its real contents.
        let mut data = fs::read(&file).unwrap();
        for at in 0..data.len() - 4 {
            if data[at..at + 4] == 5000_u32.to_le_bytes() {
                data[at..at + 4].copy_from_slice(&10_u32.to_le_bytes());
            }
        }
        fs::write(&file, data).unwrap();
        refused("a false size", LIMITS);

        let mut data = Vec::new();
        zipped(&file, &[("level.dat", b"x"), ("db/a", b"checked contents")]);
        File::open(&file).unwrap().read_to_end(&mut data).unwrap();
        fs::write(&file, &data[..data.len() / 2]).unwrap();
        refused("a truncated file", LIMITS);
        let at = ZipArchive::new(io::Cursor::new(&data))
            .unwrap()
            .by_index_raw(1)
            .unwrap()
            .data_start() as usize;
        data[at + 4..at + 8].fill(0x55);
        fs::write(&file, &data).unwrap();
        refused("altered contents", LIMITS);
        fs::write(&file, b"").unwrap();
        refused("an empty file", LIMITS);
    }

    #[test]
    fn a_backup_is_complete_or_absent() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("minecraftWorlds");
        let world = make_world(&worlds, "w", "World");
        let root = temp.path().join("velyx");
        // The game opens while the archive is being written.
        let opened = || refuse("open");
        assert!(back_up(&root, &world, false, &|_| {}, &opened).is_err());
        assert_eq!(folders(&folder(&root)), 1, "only the list");
        assert!(index(&root).data.backups.is_empty());

        // A growing file is noticed.
        let log = world.dir.join("db/000003.log");
        let mut grown = false;
        let result = archive(
            &world.dir,
            &folder(&root),
            &mut |_| {
                if !std::mem::replace(&mut grown, true) {
                    for path in [&log, &world.dir.join("level.dat")] {
                        let mut file = File::options().append(true).open(path).unwrap();
                        file.write_all(&[1; 600_000]).unwrap();
                    }
                }
            },
            &|| Ok(()),
        );
        assert!(result.is_err());
        drop(result);
        assert_eq!(folders(&folder(&root)), 1);

        fs::remove_file(world.dir.join("level.dat")).unwrap();
        assert!(back_up(&root, &world, false, &|_| {}, &|| Ok(())).is_err());
        assert_eq!(folders(&folder(&root)), 1);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_followed() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("minecraftWorlds");
        let world = make_world(&worlds, "w", "World");
        let root = temp.path().join("velyx");
        fs::write(temp.path().join("secret"), "x").unwrap();
        symlink(temp.path().join("secret"), world.dir.join("db/link")).unwrap();
        assert!(back_up(&root, &world, false, &|_| {}, &|| Ok(())).is_err());
        symlink(&world.dir, worlds.join("elsewhere")).unwrap();
        let place = Place {
            scope: String::new(),
            dir: worlds.clone(),
        };
        assert!(read_world(&place, worlds.join("elsewhere")).is_none());
        assert_eq!(folders(&folder(&root)), 1);
    }

    #[test]
    fn only_old_automatic_backups_written_by_velyx_are_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("minecraftWorlds");
        let world = make_world(&worlds, "w", "World");
        let other = make_world(&worlds, "o", "Other");
        let root = temp.path().join("velyx");
        let manual = save(&root, &world, false);
        let neighbour = save(&root, &other, true);
        let auto: Vec<_> = (0..5).map(|_| save(&root, &world, true)).collect();
        // Distinct dates, oldest first.
        index(&root)
            .commit(|i| {
                for (n, b) in i.backups.iter_mut().enumerate() {
                    b.created_ms = 1_000 + n as u64;
                }
                Ok(())
            })
            .unwrap();
        let foreign = folder(&root).join("World from a friend.mcworld");
        fs::write(&foreign, "x").unwrap();
        // The player replaced one of the files.
        fs::write(folder(&root).join(&auto[1].file), "mine now").unwrap();
        let before = snapshot(&worlds);

        prune(&root, &world.key, 2).unwrap();
        let exists = |b: &Backup| folder(&root).join(&b.file).exists();
        assert!(exists(&manual) && exists(&neighbour) && foreign.exists());
        assert_eq!(
            auto.iter().map(exists).collect::<Vec<_>>(),
            [false, true, false, true, true]
        );
        assert_eq!(index(&root).data.backups.len(), 5);
        // Zero is not a way to lose them all.
        prune(&root, &world.key, 0).unwrap();
        assert!(exists(&auto[4]) && exists(&manual));
        assert_eq!(snapshot(&worlds), before);

        let (list, _) = backups(&root);
        assert_eq!(list.len(), 5);
        assert!(
            list.iter()
                .any(|b| b.name == "World from a friend" && b.world.is_empty())
        );
    }

    #[test]
    fn unchanged_worlds_are_not_saved_twice_before_playing() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("minecraftWorlds");
        let world = make_world(&worlds, "w", "World");
        let root = temp.path().join("velyx");
        let mut lib = Library::default();
        let i = Instance::new("a".into(), "A".into(), String::new(), Kind::Uwp);
        lib.instances.push(i.clone());
        let settings = Settings {
            automatic: [(world.key.clone(), 1)].into(),
        };
        let run = |w: &World| automatic(&root, &i, w, &settings, &|_| {}).unwrap();
        run(&world);
        run(&world);
        assert_eq!(index(&root).data.backups.len(), 1);
        let first = index(&root).data.backups[0].clone();
        let later = World {
            changed_ms: first.created_ms + 1,
            ..world.clone()
        };
        run(&later);
        let backups = index(&root).data.backups;
        assert_eq!(backups.len(), 1, "one kept, the previous one replaced");
        assert_ne!(backups[0], first);
        // A deleted backup no longer counts.
        fs::remove_file(folder(&root).join(&backups[0].file)).unwrap();
        run(&world);
        let again = index(&root).data.backups;
        assert_eq!(again.len(), 1);
        assert!(folder(&root).join(&again[0].file).exists());
        assert!(before_launch(&root, &lib, &["a".into()], |_| {}).is_empty());
    }

    #[test]
    fn a_backup_deleted_by_hand_never_costs_another_one() {
        let temp = tempfile::tempdir().unwrap();
        let world = make_world(&temp.path().join("minecraftWorlds"), "w", "World");
        let root = temp.path().join("velyx");
        let exists = |b: &Backup| folder(&root).join(&b.file).exists();
        // Within one second, the next backup takes the name that became free.
        let again = (0..50)
            .find_map(|_| {
                let lost = save(&root, &world, true);
                fs::remove_file(folder(&root).join(&lost.file)).unwrap();
                let next = save(&root, &world, true);
                let same = next.file == lost.file;
                prune(&root, &world.key, 1).unwrap();
                assert!(exists(&next));
                assert_eq!(index(&root).data.backups, std::slice::from_ref(&next));
                same.then_some(next)
            })
            .expect("two backups in the same second");

        let lost: Vec<_> = (0..3).map(|_| save(&root, &world, true)).collect();
        let last = save(&root, &world, true);
        for b in &lost {
            fs::remove_file(folder(&root).join(&b.file)).unwrap();
        }
        prune(&root, &world.key, 2).unwrap();
        assert!(exists(&again) && exists(&last));
        assert_eq!(index(&root).data.backups, [again, last]);
    }

    #[test]
    fn deleting_a_backup_never_leaves_its_folder() {
        let temp = tempfile::tempdir().unwrap();
        let worlds = temp.path().join("minecraftWorlds");
        let world = make_world(&worlds, "w", "World");
        let root = temp.path().join("velyx");
        let lib = Library::default();
        let mut outside = save(&root, &world, false);
        fs::write(temp.path().join("other.mcworld"), "x").unwrap();
        outside.file = "../../other.mcworld".into();
        outside.size = 1;
        index(&root)
            .commit(|i| {
                i.backups.push(outside.clone());
                Ok(())
            })
            .unwrap();
        assert!(run(&root, &lib, Task::Delete(outside), |_| {}).is_err());
        assert!(temp.path().join("other.mcworld").exists());
        for name in ["index.json", "..", "", "a/b.mcworld", "CON.mcworld"] {
            let backup = Backup {
                file: name.into(),
                ..Default::default()
            };
            assert!(path_of(&root, &backup).is_err(), "{name}");
        }
        let known = index(&root).data.backups[0].clone();
        run(&root, &lib, Task::Delete(known.clone()), |_| {}).unwrap();
        assert!(!folder(&root).join(&known.file).exists());
        assert!(run(&root, &lib, Task::Delete(known), |_| {}).is_err());
        assert!(world.dir.join("level.dat").exists());
    }

    #[test]
    fn worlds_are_found_for_every_account() {
        let temp = tempfile::tempdir().unwrap();
        for user in ["123", "Shared", "empty"] {
            fs::create_dir_all(temp.path().join(user)).unwrap();
        }
        for user in ["123", "Shared"] {
            let worlds = temp
                .path()
                .join(user)
                .join("games/com.mojang/minecraftWorlds");
            make_world(&worlds, "w", "\u{feff}Name\r\nsecond line");
        }
        let places = gdk_places(temp.path(), "gdk");
        let scopes: Vec<_> = places.iter().map(|p| p.scope.as_str()).collect();
        assert_eq!(scopes, ["gdk/123", "gdk/Shared"]);
        let world = read_world(&places[0], places[0].dir.join("w")).unwrap();
        assert_eq!(
            (world.key.as_str(), world.name.as_str()),
            ("gdk/123/w", "Name")
        );
        assert!(world.size > 300_000);
        // Folders that are not worlds are ignored.
        fs::create_dir(places[0].dir.join("notes")).unwrap();
        assert!(read_world(&places[0], places[0].dir.join("notes")).is_none());
        // Dates that make no sense fall back to the file's own.
        fs::write(world.dir.join("level.dat"), level(i64::MAX)).unwrap();
        assert_eq!(last_played(&world.dir), None);
    }
}
