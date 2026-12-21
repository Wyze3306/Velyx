//! Choosing a version to download, and the Microsoft account that unlocks it.
use crate::catalog::{self, State, Version};
use crate::gdk::{self, Account, License};
use crate::i18n::t;
use crate::style::*;
use crate::when;
use anyhow::Result;
use eframe::egui::*;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub enum Event {
    SignIn,
    Remove(Version),
}

/// Work done away from the window.
type Pending<T> = Option<Receiver<T>>;

pub struct Downloads {
    root: PathBuf,
    /// Whether the version comes from this list rather than from the installed
    /// games. None until the player says.
    tab: Option<bool>,
    list: Vec<Version>,
    previews: bool,
    /// The number and channel, which survive a new list.
    chosen: Option<(String, bool)>,
    /// Read again after each task, since it opens the files of the game.
    state: Option<State>,
    confirm: bool,
    refresh: Pending<Result<Vec<Version>>>,
    refreshed: bool,
    problem: Option<String>,
    check: Pending<Result<Option<Account>>>,
    checked: bool,
    account: Option<Account>,
    refusal: Option<String>,
}

fn background<T: Send + 'static>(
    ctx: &Context,
    root: &Path,
    work: impl FnOnce(&Path) -> T + Send + 'static,
) -> Pending<T> {
    let (tx, rx) = mpsc::channel();
    let (ctx, root) = (ctx.clone(), root.to_path_buf());
    std::thread::spawn(move || {
        let _ = tx.send(work(&root));
        ctx.request_repaint();
    });
    Some(rx)
}

fn take<T>(pending: &mut Pending<T>) -> Option<T> {
    match pending.as_ref()?.try_recv() {
        Ok(value) => {
            *pending = None;
            Some(value)
        }
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => {
            *pending = None;
            None
        }
    }
}

impl Downloads {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.into(),
            tab: None,
            list: vec![],
            previews: false,
            chosen: None,
            state: None,
            confirm: false,
            refresh: None,
            refreshed: false,
            problem: None,
            check: None,
            checked: false,
            account: None,
            refusal: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.tab.unwrap_or(false)
    }

    pub fn open(&mut self, open: bool) {
        self.tab = Some(open);
    }

    /// Open the list, unless the player already chose where to look.
    pub fn offer(&mut self) {
        self.tab.get_or_insert(true);
    }

    /// Whether the files of the chosen version are here, as last shown.
    pub fn ready(&self) -> bool {
        self.state == Some(State::Ready)
    }

    /// Look at the files again the next time they are shown.
    pub fn stale(&mut self) {
        self.state = None;
        self.confirm = false;
    }

    pub fn signed_in(&mut self, account: Account) {
        self.account = Some(account);
        self.refusal = None;
        self.checked = true;
        self.check = None;
    }

    /// Ask only for what is on screen, and only once.
    pub fn tick(&mut self, ctx: &Context, versions: bool, account: bool) {
        match take(&mut self.refresh) {
            Some(Ok(list)) => {
                self.list = list;
                self.problem = None;
            }
            Some(Err(e)) => self.problem = Some(format!("{e:#}")),
            None => {}
        }
        match take(&mut self.check) {
            Some(Ok(account)) => {
                self.account = account;
                self.refusal = None;
            }
            Some(Err(e)) => self.refusal = Some(format!("{e:#}")),
            None => {}
        }
        if versions && !self.refreshed {
            self.refreshed = true;
            self.list = catalog::cached(&self.root);
            self.refresh = background(ctx, &self.root, catalog::refresh);
        }
        if account && !self.checked {
            self.checked = true;
            self.check = background(ctx, &self.root, gdk::account);
        }
    }

    fn shown(&self) -> impl Iterator<Item = &Version> {
        self.list.iter().filter(|v| v.preview == self.previews)
    }

    /// The version the player picked, or the newest one.
    pub fn choice(&self) -> Option<&Version> {
        self.chosen
            .as_ref()
            .and_then(|(number, preview)| {
                self.shown()
                    .find(|v| v.number == *number && v.preview == *preview)
            })
            .or_else(|| self.shown().next())
    }

    fn label(&self, v: &Version) -> String {
        let note = if catalog::supported(&v.number) && !v.preview {
            t(
                "   ·   covered by Velyx",
                "   ·   prise en charge par Velyx",
            )
        } else if self.shown().next() == Some(v) {
            t("   ·   latest", "   ·   la plus récente")
        } else {
            ""
        };
        format!("Minecraft {}{note}", v.name())
    }

    /// The list and what choosing a version means.
    pub fn show(&mut self, ui: &mut Ui) -> Option<Event> {
        let mut event = None;
        let choice = self.choice().cloned();
        ui.horizontal(|ui| {
            let mut picked = None;
            let text = match &choice {
                Some(v) => self.label(v),
                None if self.refresh.is_some() => {
                    t("Reading the list…", "Lecture de la liste…").into()
                }
                None => t("No version available", "Aucune version disponible").into(),
            };
            let width = (ui.available_width() - 190.).max(220.);
            ComboBox::from_id_salt("download")
                .width(width)
                .wrap_mode(TextWrapMode::Truncate)
                .selected_text(text)
                .show_ui(ui, |ui| {
                    for v in self.shown() {
                        let chosen = choice.as_ref() == Some(v);
                        if ui.selectable_label(chosen, self.label(v)).clicked() {
                            picked = Some((v.number.clone(), v.preview));
                        }
                    }
                });
            let mut previews = self.previews;
            if toggle(ui, &mut previews, t("Preview versions", "Versions Preview")).changed() {
                self.previews = previews;
                self.stale();
            }
            ui.label("Preview").on_hover_text(t(
                "Early versions of the game. They need the Preview licence, included with Minecraft for Windows.",
                "Les versions du jeu en avance. Elles demandent la licence Preview, incluse avec Minecraft pour Windows.",
            ));
            if picked.is_some() {
                self.chosen = picked;
                self.stale();
            }
        });
        if let Some(problem) = &self.problem {
            let again = ui
                .horizontal_wrapped(|ui| {
                    ui.colored_label(colors(ui).warn, problem);
                    ui.button(t("Try again", "Réessayer")).clicked()
                })
                .inner;
            if again {
                self.refreshed = false;
                self.problem = None;
            }
        }
        let version = self.choice()?.clone();
        let state = *self.state.get_or_insert_with(|| version.state(&self.root));
        ui.horizontal_wrapped(|ui| {
            let (text, action) = match state {
                State::Absent => (
                    t(
                        "About 2 GB to download from Microsoft. Allow 6 GB of free space.",
                        "Environ 2 Go à télécharger chez Microsoft. Prévois 6 Go d’espace libre.",
                    )
                    .to_owned(),
                    None,
                ),
                State::Started(size) => (
                    crate::trf!(
                        "Download already started   ·   {} here",
                        "Téléchargement déjà commencé   ·   {} sur ton PC",
                        when::size(size)
                    ),
                    Some(t("Start over", "Repartir de zéro")),
                ),
                State::Ready => (
                    t("Already on this computer.", "Déjà sur ton ordinateur.").to_owned(),
                    Some(t("Remove", "Supprimer")),
                ),
            };
            ui.label(dim(ui, text));
            if let Some(action) = action {
                let label = if self.confirm {
                    t("Confirm removal", "Confirmer la suppression")
                } else {
                    action
                };
                let button = ui.button(label).on_hover_text(t(
                    "Your instances keep their own files.",
                    "Tes instances gardent leurs propres fichiers.",
                ));
                if button.clicked() {
                    if self.confirm {
                        event = Some(Event::Remove(version.clone()));
                    }
                    self.confirm = !self.confirm;
                }
            }
        });
        if !catalog::supported(&version.number) {
            ui.label(dim(
                ui,
                t(
                    "Some Velyx modules are still waiting for the game data of this version.",
                    "Certains modules de Velyx attendent encore les données de jeu de cette version.",
                ),
            ));
        }
        event
    }

    /// Who unlocks the downloads, for the Accounts page and under the list.
    pub fn account(&mut self, ui: &mut Ui, preview: bool) -> Option<Event> {
        if self.check.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(dim(
                    ui,
                    t(
                        "Checking your Microsoft account…",
                        "Vérification de ton compte Microsoft…",
                    ),
                ));
            });
            return None;
        }
        let mut event = None;
        let c = colors(ui);
        let license = self.account.as_ref().map(|a| a.license(preview));
        let edition = gdk::edition(preview);
        ui.horizontal(|ui| {
            let (color, text) = match (&self.account, license) {
                (Some(a), Some(License::Owned)) => (
                    c.accent,
                    crate::trf!(
                        "{}   ·   owns {edition}",
                        "{}   ·   possède {edition}",
                        a.gamertag
                    ),
                ),
                (Some(a), Some(License::Trial)) => (
                    c.warn,
                    crate::trf!(
                        "{}   ·   trial only",
                        "{}   ·   version d’essai",
                        a.gamertag
                    ),
                ),
                (Some(a), Some(License::Refused)) => (
                    c.warn,
                    crate::trf!(
                        "{}   ·   no {edition} licence",
                        "{}   ·   pas de licence {edition}",
                        a.gamertag
                    ),
                ),
                (Some(a), _) => (
                    c.muted,
                    crate::trf!(
                        "{}   ·   licence not checked",
                        "{}   ·   licence non vérifiée",
                        a.gamertag
                    ),
                ),
                (None, _) => (
                    c.muted,
                    t("No Microsoft account", "Aucun compte Microsoft").into(),
                ),
            };
            status_dot(ui, color);
            let width = (ui.available_width() - 200.).max(120.);
            ui.allocate_ui_with_layout(
                vec2(width, 31.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(Label::new(RichText::new(&text).strong()).truncate())
                        .on_hover_text(&text);
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.account.is_some() {
                    t("Change account", "Changer de compte")
                } else {
                    t("Sign in", "Se connecter")
                };
                if ui.button(label).clicked() {
                    event = Some(Event::SignIn);
                }
            });
        });
        if let Some(refusal) = &self.refusal {
            ui.colored_label(c.warn, refusal);
        }
        if license == Some(License::Refused) {
            ui.label(dim(ui, t(
                "Sign in with the account that bought the game. If it is this one, it may have reached its limit of 10 devices.",
                "Connecte le compte qui a acheté le jeu. Si c’est bien celui-ci, il a peut-être atteint sa limite de 10 appareils.",
            )));
            if ui
                .button(t("See my devices", "Voir mes appareils"))
                .clicked()
            {
                let _ = std::process::Command::new("explorer.exe")
                    .arg(gdk::DEVICES)
                    .spawn();
            }
        } else if self.account.is_none() {
            ui.label(dim(ui, t(
                "Microsoft gives the key to the game to an account that bought it. You type your password in Microsoft’s window, never in Velyx.",
                "Microsoft donne la clé du jeu à un compte qui l’a acheté. Tu tapes ton mot de passe dans la fenêtre de Microsoft, jamais dans Velyx.",
            )));
        }
        event
    }
}

/// A list that was read before, without any connection.
#[cfg(test)]
pub fn filled(root: &Path) -> Downloads {
    let mut d = Downloads::new(root);
    d.list = vec![
        catalog::sample("1.27.0.22", true),
        catalog::sample("1.26.71.1", false),
        catalog::sample("1.26.51.1", false),
    ];
    d.refreshed = true;
    d.checked = true;
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(d: &mut Downloads, preview: bool) -> Vec<String> {
        let ctx = Context::default();
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(660., 500.))),
            ..Default::default()
        };
        let mut width = 0.;
        let output = ctx.run(input, |ctx| {
            CentralPanel::default().show(ctx, |ui| {
                d.show(ui);
                d.account(ui, preview);
                width = ui.min_rect().right();
            });
        });
        assert!(width <= 660., "{width}");
        output
            .shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_newest_version_of_the_channel_is_offered_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = filled(dir.path());
        assert_eq!(d.choice().unwrap().number, "1.26.71.1");
        d.chosen = Some(("1.26.51.1".into(), false));
        assert_eq!(d.choice().unwrap().number, "1.26.51.1");
        // A build the new list no longer has falls back to the newest one.
        d.chosen = Some(("1.0.0.0".into(), false));
        assert_eq!(d.choice().unwrap().number, "1.26.71.1");
        d.previews = true;
        assert_eq!(d.choice().unwrap().name(), "1.27.0.22 Preview");
        d.list.clear();
        assert!(d.choice().is_none());
        render(&mut d, true);
        assert!(!d.is_open());
        d.offer();
        assert!(d.is_open());
        d.open(false);
        d.offer();
        assert!(!d.is_open());
    }

    #[test]
    fn each_state_of_the_account_is_explained_in_both_languages() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = filled(dir.path());
        let account = |release| Account {
            gamertag: "Alex".into(),
            release,
            preview: License::Unknown,
        };
        for english in [true, false] {
            crate::i18n::set_english(english);
            d.account = None;
            let signed_out = render(&mut d, false);
            let label = t("Sign in", "Se connecter");
            assert!(signed_out.iter().any(|s| s == label));
            for (license, word) in [
                (License::Owned, t("owns", "possède")),
                (License::Trial, t("trial", "essai")),
                (License::Refused, t("no Minecraft", "pas de licence")),
                (License::Unknown, t("not checked", "non vérifiée")),
            ] {
                d.signed_in(account(license));
                let texts = render(&mut d, false);
                assert!(
                    texts.iter().any(|s| s.contains("Alex") && s.contains(word)),
                    "{word}: {texts:?}"
                );
            }
        }
    }

    #[test]
    fn nothing_is_asked_until_it_is_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut d = Downloads::new(dir.path());
        d.tick(&Context::default(), false, false);
        assert!(d.refresh.is_none() && d.check.is_none());
        assert!(!d.refreshed && !d.checked);
        // Nobody signed in: the answer comes from the disk alone.
        d.tick(&Context::default(), false, true);
        let answer = d.check.as_ref().unwrap().recv().unwrap();
        assert_eq!(answer.unwrap(), None);
    }
}
