use crate::i18n::t;
use crate::{
    catalog,
    files::{self, Source},
    gdk,
    model::{Instance, Kind, Library, now},
    platform,
};
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

pub enum Job {
    Discover,
    Install {
        source: Source,
        name: String,
        replace: Option<String>,
        account: String,
    },
    /// Bring a version here first, then do what `Install` does with it.
    Download {
        version: catalog::Version,
        name: String,
        replace: Option<String>,
        account: String,
    },
    Remove(catalog::Version),
    SignIn,
    Launch(Vec<String>),
    /// Start one instance and let the game join this server.
    Join(String, crate::servers::Server),
    Worlds(crate::worlds::Task),
    Sessions,
}

impl Job {
    /// Whether the player can stop it halfway and lose nothing.
    pub fn stoppable(&self) -> bool {
        matches!(self, Self::Download { .. } | Self::SignIn)
    }
}

pub enum Update {
    /// A step that runs to its end.
    Progress(String),
    /// A step the player can stop, with how far along it is when known.
    Share(String, Option<f32>),
    Account(gdk::Account),
    Sources(Vec<Source>),
    Done(Box<Library>, Result<String>, bool),
}

pub fn run(root: PathBuf, mut lib: Library, job: Job, cancel: &AtomicBool, tx: Sender<Update>) {
    let progress = |s| {
        let _ = tx.send(Update::Progress(s));
    };
    let share = |s, part| {
        let _ = tx.send(Update::Share(s, part));
    };
    let mut installed = matches!(job, Job::Install { .. });
    let result = match job {
        Job::Sessions => {
            let own = [lib.session_instance.clone()];
            let notes = crate::worlds::before_launch(&root, &lib, &own, progress);
            crate::sessions::launch(&root, &mut lib, progress).map(|ok| report(ok, notes))
        }
        Job::Discover => {
            let list = platform::sources(&root);
            let count = list.len();
            let _ = tx.send(Update::Sources(list));
            Ok(match count {
                0 => t(
                    "Choose the folder containing Minecraft.Windows.exe.",
                    "Choisis le dossier contenant Minecraft.Windows.exe.",
                )
                .into(),
                1 => t("Found one installation.", "Une installation détectée.").into(),
                _ => crate::trf!(
                    "Found {count} installations.",
                    "{count} installations détectées."
                ),
            })
        }
        Job::Install {
            source,
            name,
            replace,
            account,
        } => install(&root, &mut lib, source, &name, replace, &account, progress),
        Job::Download {
            version,
            name,
            replace,
            account,
        } => gdk::obtain(&root, &version, cancel, &share).and_then(|source| {
            let Some(source) = source else {
                return Ok(t(
                    "Stopped. The download will continue from here next time.",
                    "Arrêté. Le téléchargement reprendra ici la prochaine fois.",
                )
                .into());
            };
            // Copying the files is short and must not be left halfway.
            progress(t("Preparing files…", "Préparation des fichiers…").into());
            installed = true;
            install(&root, &mut lib, source, &name, replace, &account, progress)
        }),
        Job::Remove(version) => catalog::remove(&root, &version).map(|()| {
            crate::trf!(
                "Minecraft {} removed. Your instances are unchanged.",
                "Minecraft {} supprimé. Tes instances ne changent pas.",
                version.name()
            )
        }),
        Job::SignIn => gdk::sign_in(&root, cancel, &share).map(|account| {
            let text = crate::trf!("Signed in as {}.", "Connecté avec {}.", account.gamertag);
            let _ = tx.send(Update::Account(account));
            text
        }),
        Job::Launch(ids) => {
            let notes = crate::worlds::before_launch(&root, &lib, &ids, progress);
            launch(&root, &mut lib, ids, progress).map(|ok| report(ok, notes))
        }
        Job::Join(id, server) => join(&root, &mut lib, id, &server, progress),
        Job::Worlds(task) => crate::worlds::run(&root, &lib, task, progress),
    };
    let _ = tx.send(Update::Done(Box::new(lib), result, installed));
}

fn report(mut text: String, notes: Vec<String>) -> String {
    for note in notes {
        text.push('\n');
        text.push_str(&note);
    }
    text
}

fn join(
    root: &Path,
    lib: &mut Library,
    id: String,
    server: &crate::servers::Server,
    progress: impl Fn(String) + Copy,
) -> Result<String> {
    let i = lib
        .instances
        .iter()
        .find(|i| i.id == id)
        .context(t("Unknown instance", "Instance inconnue"))?;
    let link = crate::servers::check(i, server)?;
    let notes = crate::worlds::before_launch(root, lib, std::slice::from_ref(&id), progress);
    launch_with(root, lib, vec![id], Some(&link), progress)?;
    // The game confirms its start, never the connection. Do not claim more.
    Ok(report(
        crate::trf!(
            "Minecraft is opening {}. If it stays on the home screen, copy the address from the Servers page.",
            "Minecraft ouvre {}. S’il reste sur l’accueil, copie l’adresse depuis la page Serveurs.",
            server.name
        ),
        notes,
    ))
}

fn install(
    root: &Path,
    library: &mut Library,
    source: Source,
    name: &str,
    replace: Option<String>,
    account: &str,
    progress: impl Fn(String),
) -> Result<String> {
    ensure!(
        cfg!(windows),
        t(
            "Installation requires Windows.",
            "L’installation nécessite Windows."
        )
    );
    let mut next = library.clone();
    let index = if let Some(id) = replace {
        let n = next
            .instances
            .iter()
            .position(|i| i.id == id)
            .context(t("Unknown instance", "Instance inconnue"))?;
        let i = &mut next.instances[n];
        ensure!(
            platform::pid(root, i, &platform::processes()?).is_none(),
            t(
                "Close this instance before switching versions.",
                "Ferme cette instance avant de changer de version."
            )
        );
        ensure!(
            i.kind == source.kind,
            t(
                "Create a separate instance to switch between UWP and GDK.",
                "Crée une instance distincte pour changer de format UWP ou GDK."
            )
        );
        i.game_version.clone_from(&source.version);
        n
    } else {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
            t(
                "Choose a name between 1 and 64 characters.",
                "Choisis un nom de 1 à 64 caractères."
            )
        );
        ensure!(
            !next
                .instances
                .iter()
                .any(|i| i.name.to_lowercase() == name.to_lowercase()),
            t(
                "An instance with this name already exists.",
                "Une instance porte déjà ce nom."
            )
        );
        let id = next.next_id(root, name);
        next.instances.push(Instance::new(
            id.clone(),
            name.into(),
            source.version.clone(),
            source.kind,
        ));
        ensure!(
            account.is_empty()
                || !next
                    .accounts
                    .iter()
                    .any(|a| a.id == account && !a.instance_id.is_empty()),
            t(
                "This account is already linked to an instance.",
                "Ce compte est déjà associé à une instance."
            )
        );
        next.bind(&id, account)?;
        next.instances.len() - 1
    };
    let instance = &next.instances[index];
    let dest = instance.dir(root);
    let stage = files::stage(root, &source, instance, !library.copy_files, &mut |n| {
        progress(crate::trf!(
            "Installing {}   ·   {n} files",
            "Installation de {}   ·   {n} fichiers",
            instance.name
        ))
    })?;
    ensure!(
        platform::pid(root, instance, &platform::processes()?).is_none(),
        t(
            "The game just started. Close it and try again.",
            "Le jeu vient de démarrer. Ferme-le avant de réessayer."
        )
    );
    let mut registered = false;
    let result = files::replace(stage, &dest, || {
        platform::register(root, &mut next.instances[index], true)?;
        registered = next.instances[index].kind == Kind::Uwp;
        if index == library.instances.len()
            && let Some(prefs) = library.preferences
        {
            next.instances[index].profile = prefs.install(root, &next.instances[index])?;
            next.instances[index].guided = true;
        }
        next.save(root)?;
        *library = next;
        Ok(())
    });
    if let Err(e) = result {
        if let Some(old) = library.instances.get_mut(index)
            && old.kind == Kind::Uwp
            && dest.is_dir()
        {
            platform::register(root, old, true).with_context(|| {
                crate::trf!(
                    "{e:#}. Could not register the previous version again",
                    "{e:#}. Réenregistrement de l’ancienne version impossible"
                )
            })?;
        } else if registered && !dest.exists() {
            return Err(e.context(t(
                "Could not save the library after registration",
                "Écriture de la bibliothèque impossible après enregistrement",
            )));
        }
        return Err(e);
    }
    Ok(crate::trf!(
        "“{}” is ready to play.",
        "L’instance « {} » est prête.",
        library.instances[index].name
    ))
}

fn start_one(
    root: &Path,
    i: &mut Instance,
    language: &str,
    timeout: u32,
    simple: bool,
    dark: bool,
    link: Option<&str>,
) -> Result<String> {
    let folder = i.dir(root);
    files::managed(&folder)?;
    let source = files::inspect(&folder)?;
    i.kind = source.kind;
    i.game_version = source.version;
    ensure!(
        platform::pid(root, i, &platform::processes()?).is_none(),
        t("Already running", "Déjà ouverte")
    );
    platform::register(root, i, false)?;
    if i.inject_velyx {
        files::setup_client(root, i, language, simple, dark)?;
        platform::prepare(root, i)?;
    }
    let mut child = platform::start(root, i, link)?;
    let until = Instant::now() + Duration::from_secs(timeout.into());
    let mut candidate = None;
    let mut exit = None;
    loop {
        if let Some(game) = platform::pid(root, i, &platform::processes()?) {
            let (id, since) = candidate.get_or_insert((game, Instant::now()));
            if *id != game {
                *id = game;
                *since = Instant::now();
            }
            if since.elapsed() >= Duration::from_secs(2) {
                i.last_played_ms = now();
                if i.inject_velyx {
                    platform::client(root, i, game).context(t(
                        "The game started without the Velyx client",
                        "Jeu ouvert sans le client Velyx",
                    ))?;
                }
                return Ok(if simple {
                    crate::trf!("{} is running.", "{} est ouverte.", i.name)
                } else {
                    format!("{}   ·   PID {game}", i.name)
                });
            }
        } else {
            candidate = None;
        }
        if let Some(proc) = &mut child
            && let Some(code) = proc.try_wait()?
        {
            exit = code.code();
            child = None;
        }
        if Instant::now() >= until {
            if let Some(code) = exit {
                bail!(crate::trf!(
                    "Minecraft closed (0x{code:08X}). Check Gaming Services and your Xbox sign-in.",
                    "Minecraft s’est arrêté (0x{code:08X}). Vérifie Gaming Services et la connexion Xbox."
                ))
            }
            bail!(crate::trf!(
                "No Minecraft process was detected in {} after {timeout} seconds.",
                "Aucun processus Minecraft confirmé dans {} après {timeout} s.",
                folder.display()
            ))
        }
        thread::sleep(Duration::from_millis(180));
    }
}

pub(crate) fn launch(
    root: &Path,
    library: &mut Library,
    ids: Vec<String>,
    progress: impl Fn(String),
) -> Result<String> {
    launch_with(root, library, ids, None, progress)
}

fn launch_with(
    root: &Path,
    library: &mut Library,
    ids: Vec<String>,
    link: Option<&str>,
    progress: impl Fn(String),
) -> Result<String> {
    ensure!(
        !ids.is_empty()
            && ids
                .iter()
                .all(|id| library.instances.iter().any(|i| !i.archived && &i.id == id)),
        t(
            "Select an existing instance that hasn’t been archived.",
            "Sélection vide, archivée ou inconnue"
        )
    );
    let mut messages = vec![];
    let mut errors = false;
    // One worker per unique instance. Each owns only its own row, and results
    // are persisted in a single transaction after the whole group has settled.
    let mut selected = library
        .instances
        .iter_mut()
        .filter(|i| !i.archived && ids.contains(&i.id));
    let language = &library.language;
    let timeout = library.launch_timeout;
    let simple = !library.advanced;
    let dark = library.dark;
    loop {
        let group: Vec<_> = selected.by_ref().take(4).collect();
        if group.is_empty() {
            break;
        }
        progress(crate::trf!(
            "Launching   ·   {}",
            "Démarrage   ·   {}",
            group
                .iter()
                .map(|i| i.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
        thread::scope(|scope| {
            let workers: Vec<_> = group
                .into_iter()
                .map(|i| {
                    scope.spawn(move || {
                        let before = i.last_played_ms;
                        let result = start_one(root, i, language, timeout, simple, dark, link);
                        (i, before, result)
                    })
                })
                .collect();
            for worker in workers {
                match worker.join() {
                    Ok((i, before, res)) => {
                        if before != i.last_played_ms
                            && let Some(account) =
                                library.accounts.iter_mut().find(|a| a.instance_id == i.id)
                        {
                            account.last_used_ms = i.last_played_ms;
                        }
                        match res {
                            Ok(ok) => messages.push(ok),
                            Err(e) => {
                                errors = true;
                                messages.push(format!("{} — {e:#}", i.name));
                            }
                        }
                    }
                    Err(_) => {
                        errors = true;
                        messages.push(
                            t(
                                "One of the launches was interrupted.",
                                "Une tâche de lancement s’est interrompue.",
                            )
                            .into(),
                        );
                    }
                }
            }
        });
    }
    library.save(root)?;
    let summary = messages.join("\n");
    if errors {
        bail!("{summary}")
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn a_downloaded_version_becomes_an_instance_and_can_be_removed_after() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let version = catalog::sample("1.26.51.1", false);
        let folder = version.folder(root);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(files::GAME), "MZ").unwrap();
        std::fs::write(
            folder.join("MicrosoftGame.Config"),
            r#"<Game><Identity Version="1.26.5101.0"/></Game>"#,
        )
        .unwrap();
        let start = |lib: Library, job: Job| {
            let (tx, rx) = std::sync::mpsc::channel();
            run(root.into(), lib, job, &AtomicBool::new(false), tx);
            rx.into_iter()
                .find_map(|update| match update {
                    Update::Done(lib, result, installed) => Some((*lib, result, installed)),
                    _ => None,
                })
                .unwrap()
        };
        let job = Job::Download {
            version: version.clone(),
            name: "Survival".into(),
            replace: None,
            account: String::new(),
        };
        let (lib, result, installed) = start(Library::default(), job);
        assert!(installed, "{result:?}");
        let game = lib.instances[0].dir(root).join(files::GAME);
        assert_eq!(std::fs::read(&game).unwrap(), b"MZ");
        // The instance does not depend on the files it was made from.
        let (lib, result, installed) = start(lib, Job::Remove(version));
        assert!(result.is_ok() && !installed);
        assert!(!folder.exists() && game.is_file());
        assert_eq!(lib.instances.len(), 1);
    }

    #[test]
    fn failed_launch_does_not_mark_a_label_used() {
        let root = tempfile::tempdir().unwrap();
        let mut lib = Library::default();
        lib.instances
            .push(Instance::new("x".into(), "X".into(), "1".into(), Kind::Gdk));
        let id = lib.add_account("Test").unwrap();
        lib.bind("x", &id).unwrap();
        assert!(launch(root.path(), &mut lib, vec!["x".into(), "x".into()], |_| {}).is_err());
        assert_eq!(lib.accounts[0].last_used_ms, 0);
    }
}

#[test]
#[cfg(windows)]
#[ignore = "requires tests/game_fixture.rs compiled to VELYX_TEST_GAME"]
fn windows_group_launch() -> Result<()> {
    use std::collections::BTreeSet;
    use std::fs;
    let file = std::env::var_os("VELYX_TEST_GAME").context("Test executable missing")?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let source = root.join("versions/1.26.52");
    fs::create_dir_all(&source)?;
    fs::copy(file, source.join(files::GAME))?;
    fs::write(
        source.join("MicrosoftGame.Config"),
        r#"<Game><Identity Version="1.26.52"/></Game>"#,
    )?;
    let mut lib = Library::default();
    for name in ["alpha", "beta", "gamma"] {
        let label = lib.add_account(name)?;
        install(
            root,
            &mut lib,
            files::inspect(&source)?,
            name,
            None,
            &label,
            |_| {},
        )?;
        lib.instances.last_mut().unwrap().inject_velyx = false;
    }
    let ids: Vec<_> = lib.instances.iter().map(|i| i.id.clone()).collect();
    // Exercise a different future version string without a hard-coded list.
    fs::write(
        lib.instances[2].dir(root).join("MicrosoftGame.Config"),
        r#"<Game><Identity Version="1.27.0.99"/></Game>"#,
    )?;
    lib.session_instance.clone_from(&ids[2]);
    lib.save(root)?;
    assert!(crate::sessions::fixture_request(root, "bad-sid".into()).is_err());
    assert!(!lib.instances[2].dir(root).join("started.txt").exists());
    launch(root, &mut lib, ids[..2].to_vec(), |_| {})?;
    crate::sessions::fixture_request(root, crate::identity::current()?)?;
    lib = Library::open(root)?;
    assert_eq!(lib.instances[2].game_version, "1.27.0.99");
    let snapshot = platform::processes()?;
    let reopened = Library::open(root)?;
    let mut pids = BTreeSet::new();
    for i in &reopened.instances {
        let pid = platform::pid(root, i, &snapshot).context("missing game")?;
        assert!(pids.insert(pid));
        assert_eq!(
            fs::read_to_string(i.dir(root).join("started.txt"))?,
            pid.to_string()
        );
        assert_eq!(
            reopened.account(&i.id).unwrap().last_used_ms,
            i.last_played_ms
        );
        assert!(i.last_played_ms > 0);
    }
    assert_eq!(pids.len(), 3);
    platform::simultaneous(&pids.iter().copied().collect::<Vec<_>>())?;
    let first = *pids.first().unwrap();
    assert!(platform::simultaneous(&[first, first]).is_err());
    assert!(launch(root, &mut lib, ids, |_| {}).is_err());
    for i in &lib.instances {
        fs::write(i.dir(root).join("stop"), b"")?;
    }
    for _ in 0..50 {
        let snapshot = platform::processes()?;
        if lib
            .instances
            .iter()
            .all(|i| platform::pid(root, i, &snapshot).is_none())
        {
            assert!(platform::simultaneous(&[first]).is_err());
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    bail!("closed games still detected")
}
