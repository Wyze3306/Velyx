//! The same thing without a window, for shortcuts and scripts.
use crate::{game, i18n::t, platform, settings::Settings};
use anyhow::{Context, Result, bail, ensure};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// Exit code when no game was there to inject. The others are `Outcome` values.
const NO_GAME: i32 = 10;
const BAD_USAGE: i32 = 64;

#[derive(Debug, Default, PartialEq)]
struct Request {
    dll: Option<PathBuf>,
    pid: Option<u32>,
    wait: u64,
    help: bool,
}

fn parse(arguments: &[String]) -> Result<Request> {
    let mut request = Request::default();
    let mut rest = arguments.iter();
    while let Some(argument) = rest.next() {
        let mut value = || {
            rest.next().with_context(|| {
                crate::trf!("{argument} needs a value", "{argument} attend une valeur")
            })
        };
        match argument.as_str() {
            "--inject" => {}
            "--dll" => request.dll = Some(value()?.into()),
            "--pid" => request.pid = Some(value()?.parse()?),
            "--wait" => request.wait = value()?.parse()?,
            "--help" | "-h" | "/?" => request.help = true,
            _ => bail!(crate::trf!(
                "Unknown option: {argument}",
                "Option inconnue : {argument}"
            )),
        }
    }
    Ok(request)
}

fn help() -> &'static str {
    t(
        "Velyx-Injector --inject [--dll FILE] [--pid PROCESS] [--wait SECONDS]\n\
         Puts Velyx.dll into Minecraft and exits. Without options, opens the window.\n\
         Exit code: 0 done, 7 already there, 10 game not found.",
        "Velyx-Injector --inject [--dll FICHIER] [--pid PROCESSUS] [--wait SECONDES]\n\
         Met Velyx.dll dans Minecraft puis se ferme. Sans option, ouvre la fenêtre.\n\
         Code de sortie : 0 réussi, 7 déjà présent, 10 jeu introuvable.",
    )
}

fn inject(request: Request, settings: &Settings) -> Result<i32> {
    let dll = request
        .dll
        .or_else(|| settings.dll.clone())
        .or_else(platform::beside);
    let dll = dll.context(t(
        "Velyx.dll is not beside the injector. Use --dll.",
        "Velyx.dll n’est pas à côté de l’injecteur. Utilise --dll.",
    ))?;
    ensure!(
        dll.is_file(),
        crate::trf!("{} does not exist", "{} n’existe pas", dll.display())
    );

    let deadline = Instant::now() + Duration::from_secs(request.wait);
    let pid = loop {
        let found = request.pid.or_else(|| {
            let games = game::find(&dll);
            games
                .iter()
                .find(|g| !g.loaded)
                .or(games.first())
                .map(|g| g.pid)
        });
        if let Some(pid) = found {
            break pid;
        }
        if Instant::now() >= deadline {
            println!(
                "{}",
                t("Minecraft is not running.", "Minecraft n’est pas ouvert.")
            );
            return Ok(NO_GAME);
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    let (outcome, detail) = game::inject(pid, &dll);
    println!("{}", outcome.message());
    if !outcome.success() && !detail.is_empty() {
        println!("{detail}");
    }
    Ok(outcome as i32)
}

pub fn run(arguments: &[String], settings: &Settings) -> i32 {
    platform::attach_console();
    let result = parse(arguments).and_then(|request| {
        if request.help {
            println!("{}", help());
            return Ok(0);
        }
        inject(request, settings)
    });
    result.unwrap_or_else(|error| {
        eprintln!("{error:#}");
        BAD_USAGE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn reads_every_option_and_refuses_the_others() {
        let request = parse(&words("--inject --dll a.dll --pid 42 --wait 5")).unwrap();
        assert_eq!(
            request,
            Request {
                dll: Some("a.dll".into()),
                pid: Some(42),
                wait: 5,
                help: false
            }
        );
        assert!(parse(&words("--dll")).is_err());
        assert!(parse(&words("--pid many")).is_err());
        assert!(parse(&words("--now")).is_err());
        assert!(parse(&words("--help")).unwrap().help);
    }
}
