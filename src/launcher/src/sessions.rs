//! Launch one opted-in GDK instance per Windows user. The child reads only
//! its own library. No paths, user profile data or Xbox credentials cross over.
use crate::i18n::t;
use crate::model::{Kind, Library};
use anyhow::{Context, Result, ensure};

pub fn names(input: &str) -> Result<Vec<&str>> {
    let list: Vec<_> = input
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    ensure!(
        list.len() <= 3,
        t(
            "Choose up to three other users.",
            "Choisis jusqu’à trois autres utilisateurs."
        )
    );
    for user in &list {
        ensure!(
            user.len() <= 256
                && !user.starts_with('-')
                && !user.contains(['"', '/', ':', '*', '?', '<', '>', '|'])
                && !user.chars().any(char::is_control)
                && user.matches('\\').count() <= 1
                && user.split('\\').all(|s| !s.trim().is_empty()),
            t(
                "Enter one Windows user per line in the format PC\\username.",
                "Indique un utilisateur Windows par ligne, au format PC\\nom."
            )
        );
    }
    Ok(list)
}

pub fn selected(lib: &Library) -> Result<&str> {
    lib.instances
        .iter()
        .find(|i| i.id == lib.session_instance && !i.archived && i.kind == Kind::Gdk)
        .map(|i| i.id.as_str())
        .context(t(
            "Go to Accounts, choose an Xbox (GDK) instance for this Windows user and save it.",
            "Dans Comptes, choisis et enregistre une instance Xbox (GDK) pour cet utilisateur Windows.",
        ))
}

#[cfg(any(windows, test))]
fn preflight(
    input: &str,
    me: String,
    mut resolve: impl FnMut(&str) -> Result<String>,
) -> Result<Vec<(&str, String)>> {
    let mut seen = std::collections::HashSet::from([me]);
    let list = names(input)?;
    ensure!(
        !list.is_empty(),
        t(
            "Add another Windows user.",
            "Ajoute un autre utilisateur Windows."
        )
    );
    list.into_iter()
        .map(|name| {
            let sid = resolve(name)?;
            ensure!(
                seen.insert(sid.clone()),
                crate::trf!(
                    "{name} matches a Windows user you already selected.",
                    "{name} correspond à un utilisateur Windows déjà sélectionné."
                )
            );
            Ok((name, sid))
        })
        .collect()
}

// The one-use loopback receipt distinguishes runas starting from an actual
// game process surviving startup. The child can only start its saved choice.
#[cfg(any(windows, test))]
mod receipt {
    use crate::i18n::t;
    use anyhow::{Context, Result, bail, ensure};
    use std::io::{ErrorKind, Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::time::{Duration, Instant};

    pub struct Listener {
        socket: TcpListener,
        key: [u8; 16],
    }

    impl Listener {
        pub fn new() -> Result<Self> {
            let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
            socket.set_nonblocking(true)?;
            let mut key = [0; 16];
            getrandom::fill(&mut key).context(t(
                "Could not prepare the session",
                "Impossible de préparer la session",
            ))?;
            Ok(Self { socket, key })
        }

        pub fn args(&self) -> Result<String> {
            Ok(format!(
                "{} {:032x}",
                self.socket.local_addr()?.port(),
                u128::from_be_bytes(self.key)
            ))
        }

        pub fn wait(self, mut still_valid: impl FnMut() -> Result<()>) -> Result<u32> {
            let limit = Instant::now() + Duration::from_secs(180);
            while Instant::now() < limit {
                still_valid()?;
                let mut stream = match self.socket.accept() {
                    Ok((socket, _)) => socket,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                };
                stream.set_nonblocking(false)?;
                stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                let mut key = [0; 16];
                if stream.read_exact(&mut key).is_err() || key != self.key {
                    continue;
                }
                stream.write_all(b"V")?;
                stream.set_read_timeout(Some(Duration::from_secs(150)))?;
                let mut result = [0; 4];
                stream.read_exact(&mut result).context(t(
                    "The other launcher did not confirm that the game started.",
                    "Le second lanceur n’a pas confirmé le démarrage.",
                ))?;
                let pid = u32::from_be_bytes(result);
                ensure!(
                    pid != 0,
                    t(
                        "Launch not confirmed. Check the message in the other launcher.",
                        "Démarrage non confirmé. Consulte le message du second lanceur."
                    )
                );
                return Ok(pid);
            }
            bail!(t(
                "Velyx did not respond. Check the password in the Windows prompt and make sure this user can run Velyx.exe.",
                "Aucune réponse de Velyx. Vérifie le mot de passe dans la fenêtre Windows et les droits sur Velyx.exe."
            ))
        }
    }

    pub fn connect(port: &str, key: &str) -> Result<TcpStream> {
        let address = (Ipv4Addr::LOCALHOST, port.parse::<u16>()?).into();
        let key = u128::from_str_radix(key, 16)?.to_be_bytes();
        let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.write_all(&key)?;
        let mut response = [0];
        stream.read_exact(&mut response)?;
        ensure!(
            response == *b"V",
            t(
                "The session request has expired.",
                "Demande de session expirée."
            )
        );
        Ok(stream)
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::{engine, files, identity, model, platform};
    use std::io::Write;
    use std::path::Path;

    fn start(root: &Path, lib: &mut Library) -> Result<u32> {
        let id = selected(lib)?.to_owned();
        let instance = lib.instances.iter().find(|i| i.id == id).unwrap();
        let folder = instance.dir(root);
        files::managed(&folder)?;
        ensure!(
            files::inspect(&folder)?.kind == Kind::Gdk,
            t(
                "Choose a GDK installation.",
                "Sélectionne une installation GDK."
            )
        );
        if let Some(pid) = platform::pid(root, instance, &platform::processes()?) {
            return Ok(pid);
        }
        engine::launch(root, lib, vec![id.clone()], |_| {})?;
        let instance = lib
            .instances
            .iter()
            .find(|i| i.id == id)
            .context(t("Instance not found", "Instance manquante"))?;
        platform::pid(root, instance, &platform::processes()?).context(t(
            "The game closed just after launch.",
            "Le jeu s’est fermé après son démarrage.",
        ))
    }

    pub fn receive(root: &Path, args: &[String]) -> Result<()> {
        let (_, lifetime) = accept(args, || {
            identity::check_roaming(root)?;
            Ok(root)
        })?;
        // No launcher lock or socket while waiting. The account can open
        // the UI again, and the wait does not poll the CPU.
        lifetime.wait();
        Ok(())
    }

    fn accept<'a>(
        args: &[String],
        profile: impl FnOnce() -> Result<&'a Path>,
    ) -> Result<(u32, platform::GameLifetime)> {
        let [expected, port, key] = args else {
            anyhow::bail!(t(
                "Incomplete session request.",
                "Demande de session incomplète."
            ))
        };
        let mut stream = receipt::connect(port, key)?;
        let result = (|| {
            ensure!(
                *expected == identity::current()?,
                t(
                    "The signed-in Windows account differs from the one requested.",
                    "Le compte Windows ouvert diffère du compte demandé."
                )
            );
            let root = profile()?;
            let _guard = model::lock(root)?;
            let pid = start(root, &mut Library::open(root)?)?;
            Ok((pid, platform::GameLifetime::open(pid)?))
        })();
        let pid = result.as_ref().map_or(0, |(pid, _)| *pid);
        stream.write_all(&pid.to_be_bytes())?;
        result
    }

    #[cfg(test)]
    pub fn fixture_request(root: &Path, expected: String) -> Result<()> {
        // Exercise the real child protocol with a disposable library. This runs as
        // the test user and does not prompt CI for a second Windows account.
        let request = receipt::Listener::new()?;
        let mut args = vec![expected];
        args.extend(request.args()?.split_whitespace().map(str::to_owned));
        std::thread::scope(|scope| {
            let client = scope.spawn(|| accept(&args, || Ok(root)).map(|(pid, _)| pid));
            let response = request.wait(|| Ok(()));
            let started = client.join().unwrap();
            assert_eq!(response.is_ok(), started.is_ok());
            assert_eq!(response?, started?);
            Ok(())
        })
    }

    pub fn launch(root: &Path, lib: &mut Library, progress: impl Fn(String)) -> Result<String> {
        identity::check_roaming(root)?;
        let users = lib.session_users.clone();
        let plan = preflight(&users, identity::current()?, identity::resolve)?;
        progress(t("Launching your instance…", "Ouverture de ton instance…").into());
        let mut games = vec![start(root, lib)?];
        for (name, sid) in plan {
            let count = games.len();
            progress(crate::trf!(
                "{name} · Finish signing in at the Windows prompt.",
                "{name} · Termine la connexion dans la fenêtre Windows."
            ));
            let request = receipt::Listener::new()?;
            let args = format!(" --velyx-session {sid} {}", request.args()?);
            let mut child = platform::other_user(name, &args)?;
            let pid = request
                .wait(|| {
                    if let Some(status) = child.try_wait()? {
                        ensure!(
                            status.success(),
                            t(
                                "Windows denied the sign-in or access to the launcher.",
                                "Windows a refusé la connexion ou l’accès au lanceur."
                            )
                        );
                    }
                    Ok(())
                })
                .with_context(|| {
                    crate::trf!(
                        "Could not launch for {name}. Games started so far · {count}",
                        "{count} démarrage(s) confirmé(s). Échec pour {name}"
                    )
                })?;
            games.push(pid);
        }
        platform::simultaneous(&games)?;
        let count = games.len();
        Ok(crate::trf!(
            "{count} Minecraft processes are running under separate Windows accounts. Check each gamertag in-game.",
            "{count} processus Minecraft confirmés sous des utilisateurs Windows distincts. Vérifie les gamertags en jeu."
        ))
    }
}
#[cfg(windows)]
pub use win::*;

#[cfg(not(windows))]
pub fn launch(_: &std::path::Path, _: &mut Library, _: impl Fn(String)) -> Result<String> {
    anyhow::bail!(t(
        "Running multiple sessions requires Windows.",
        "Windows est requis pour lancer plusieurs sessions."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn preflight_explains_duplicate_accounts_in_both_languages() {
        let duplicate = || {
            preflight("Alex", "self".into(), |_| Ok("self".into()))
                .unwrap_err()
                .to_string()
        };
        assert_eq!(
            duplicate(),
            "Alex correspond à un utilisateur Windows déjà sélectionné."
        );
        crate::i18n::set_english(true);
        assert_eq!(
            duplicate(),
            "Alex matches a Windows user you already selected."
        );
        assert_eq!(
            names("/").unwrap_err().to_string(),
            r"Enter one Windows user per line in the format PC\username."
        );
        crate::i18n::set_english(false);
    }

    #[test]
    fn preflight_rejects_duplicate_accounts_including_aliases() {
        let resolve = |s: &str| Ok(s.split('\\').next_back().unwrap().to_lowercase());
        for input in [
            "",
            "me",
            "PC\\Joe\njoe",
            "A\nB\nC\nD",
            "/savecred",
            "x\" y",
            "a\\b\\c",
            "a\0b",
        ] {
            assert!(preflight(input, "me".into(), resolve).is_err(), "{input}");
        }
        assert_eq!(
            preflight("  PC\\Zoé\r\n\nPC\\Ben ", "me".into(), resolve)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn incoming_session_needs_an_explicit_live_gdk_choice() {
        let mut lib = Library::default();
        lib.instances.push(crate::model::Instance::new(
            "one".into(),
            "One".into(),
            "1.26.52".into(),
            Kind::Gdk,
        ));
        assert!(selected(&lib).is_err());
        lib.session_instance = "one".into();
        assert_eq!(selected(&lib).unwrap(), "one");
        lib.instances[0].archived = true;
        assert!(selected(&lib).is_err());
        lib.instances[0].archived = false;
        lib.instances[0].kind = Kind::Uwp;
        assert!(selected(&lib).is_err());
    }

    #[test]
    fn receipt_requires_a_matching_request_and_positive_result() -> Result<()> {
        for success in [true, false] {
            let request = receipt::Listener::new()?;
            let args = request.args()?;
            let (port, key) = args.split_once(' ').unwrap();
            let handle = std::thread::spawn(move || request.wait(|| Ok(())));
            let wrong = format!("{:032x}", u128::from_str_radix(key, 16)? ^ 1);
            assert!(receipt::connect(port, &wrong).is_err());
            let mut stream = receipt::connect(port, key)?;
            stream.write_all(&u32::from(success).to_be_bytes())?;
            assert_eq!(handle.join().unwrap().is_ok(), success);
        }
        Ok(())
    }
}
