use crate::i18n::t;
use crate::{
    catalog,
    downloads::{self, Downloads},
    editor::{self, Editor},
    engine::{self, Job, Update},
    files::{self, Source},
    model::{Account, Instance, Kind, Library},
    options::{self, Preset},
    patcher::Patcher,
    platform,
    quick::{Item, Palette as Quick},
    servers::{self, Games, Servers},
    stats::Stats,
    style::*,
    welcome::{self, Preferences},
    when,
    worlds::{self, Worlds},
};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Home,
    Servers,
    Worlds,
    Stats,
    Accounts,
    Modules,
    Patcher,
    Settings,
    Create,
    Detail,
}

#[derive(Clone)]
enum Command {
    Page(Page),
    Launch(String),
    Join(String, servers::Server),
    Theme,
}

/// Favourite servers shown on the home page.
const HOME_SERVERS: usize = 2;

pub struct Launcher {
    ctx: Context,
    root: PathBuf,
    library: Library,
    page: Page,
    mark: TextureHandle,
    scene: TextureHandle,
    patcher: Option<Patcher>,
    memory: BTreeMap<u32, u64>,
    profiles: Vec<String>,
    tuning_cache: BTreeMap<String, Option<bool>>,
    task: Option<Receiver<Update>>,
    /// Raised to stop the task. Absent while the task has to reach its end.
    cancel: Option<Arc<AtomicBool>>,
    progress: Option<f32>,
    /// The window closes as soon as the task it stopped is over.
    closing: bool,
    downloads: Downloads,
    status: String,
    error: bool,
    sources: Vec<Source>,
    source: usize,
    manual: String,
    name: String,
    account: String,
    session_users: String,
    session_instance: String,
    alias: String,
    selected: BTreeSet<String>,
    current: String,
    draft: Option<Instance>,
    edit_account: Option<Account>,
    editor: Option<Editor>,
    active: BTreeMap<String, u32>,
    clock: SessionClock,
    last_scan: Instant,
    last_save: Instant,
    power: bool,
    archive: bool,
    confirm: Option<String>,
    welcome: Option<Preferences>,
    servers: Servers,
    worlds: Worlds,
    stats: Stats,
    quick: Quick,
}

impl Launcher {
    pub fn new(ctx: &Context, root: PathBuf, library: Library) -> Self {
        configure(ctx, library.dark);
        let mut app = Self {
            ctx: ctx.clone(),
            servers: Servers::new(&root),
            worlds: Worlds::new(&root),
            stats: Stats::new(&root),
            downloads: Downloads::new(&root),
            quick: Quick::default(),
            root,
            scene: panorama(ctx, library.dark),
            patcher: None,
            memory: BTreeMap::new(),
            profiles: vec![],
            tuning_cache: BTreeMap::new(),
            session_users: library.session_users.clone(),
            session_instance: library.session_instance.clone(),
            welcome: if library.instances.is_empty() && !library.welcome_done {
                Some(Preferences::suggest(&library))
            } else {
                None
            },
            library,
            page: Page::Home,
            mark: texture(ctx),
            task: None,
            cancel: None,
            progress: None,
            closing: false,
            status: String::new(),
            error: false,
            sources: vec![],
            source: 0,
            manual: String::new(),
            name: String::new(),
            account: String::new(),
            alias: String::new(),
            selected: BTreeSet::new(),
            current: String::new(),
            draft: None,
            edit_account: None,
            editor: None,
            active: BTreeMap::new(),
            clock: SessionClock::default(),
            last_scan: Instant::now(),
            last_save: Instant::now(),
            power: false,
            archive: false,
            confirm: None,
        };
        app.scan();
        app
    }

    fn set_status(&mut self, result: Result<String>) {
        self.error = result.is_err();
        self.status = result.unwrap_or_else(|e| format!("{e:#}"));
    }

    fn commit(&mut self, edit: impl FnOnce(&mut Library) -> Result<()>, message: &str) -> bool {
        let mut next = self.library.clone();
        let result = edit(&mut next).and_then(|_| next.save(&self.root));
        if let Err(e) = result {
            self.set_status(Err(e));
            return false;
        }
        self.library = next;
        self.set_status(Ok(message.into()));
        true
    }

    fn job(&mut self, job: Job) {
        if self.task.is_some() {
            return;
        }
        self.set_status(Ok(match &job {
            Job::Launch(_) | Job::Join(..) | Job::Sessions => t("Launching…", "Démarrage…"),
            Job::Worlds(_) => t("Preparing…", "Préparation…"),
            Job::Discover => t("Looking for installed versions…", "Recherche des versions…"),
            Job::Install { .. } => t("Preparing files…", "Préparation des fichiers…"),
            Job::Download { .. } => t("Preparing the download…", "Préparation du téléchargement…"),
            Job::Remove(_) => t("Removing files…", "Suppression des fichiers…"),
            Job::SignIn => t("Contacting Microsoft…", "Connexion à Microsoft…"),
        }
        .into()));
        let root = self.root.clone();
        let library = self.library.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.task = Some(rx);
        self.cancel = job.stoppable().then(|| cancel.clone());
        // Draw the busy state immediately. Wake the event loop as soon as the
        // worker finishes, even when the launcher is idle or unfocused.
        self.ctx.request_repaint();
        let context = self.ctx.clone();
        std::thread::spawn(move || {
            engine::run(root, library, job, &cancel, tx);
            context.request_repaint();
        });
    }

    fn receive(&mut self) {
        while let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(Update::Progress(text)) => {
                    self.status = text;
                    self.progress = None;
                    self.cancel = None;
                }
                Ok(Update::Share(text, part)) => {
                    if !self.stopping() {
                        self.status = text;
                        self.progress = part;
                    }
                }
                Ok(Update::Account(account)) => self.downloads.signed_in(account),
                Ok(Update::Sources(list)) => {
                    // Without the game on this computer, offer to download it.
                    if list.is_empty() {
                        self.downloads.offer();
                    }
                    self.sources = list;
                    self.source = 0;
                }
                Ok(Update::Done(library, result, installed)) => {
                    self.library = *library;
                    self.end_task();
                    if result.is_ok() && !matches!(self.page, Page::Create | Page::Detail) {
                        self.selected.clear();
                    }
                    if result.is_ok() && installed {
                        self.page = Page::Home;
                        self.name.clear();
                        self.account.clear();
                    }
                    self.set_status(result);
                    self.worlds.stale();
                    self.stats.stale();
                    self.downloads.stale();
                    self.scan();
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.end_task();
                    self.set_status(Err(anyhow::anyhow!(t(
                        "Task interrupted. Check your library before trying again.",
                        "Tâche interrompue. Vérifie la bibliothèque avant de réessayer."
                    ))));
                }
            }
        }
    }

    fn end_task(&mut self) {
        self.task = None;
        self.cancel = None;
        self.progress = None;
        if std::mem::take(&mut self.closing) {
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn stopping(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// Ask the task to end early. False when it has to reach its end.
    fn stop(&mut self) -> bool {
        let Some(cancel) = &self.cancel else {
            return false;
        };
        cancel.store(true, Ordering::Relaxed);
        self.status = t("Stopping…", "Arrêt en cours…").into();
        self.progress = None;
        true
    }

    fn on_downloads(&mut self, event: Option<downloads::Event>) {
        match event {
            None => {}
            Some(downloads::Event::SignIn) => self.job(Job::SignIn),
            Some(downloads::Event::Remove(version)) => {
                // The removed files were also offered as an installed version.
                self.sources.clear();
                self.job(Job::Remove(version));
            }
        }
    }

    fn scan(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_scan);
        self.last_scan = now;
        if self.library.instances.is_empty() && self.active.is_empty() {
            return;
        }
        let processes = match platform::processes() {
            Ok(p) => p,
            Err(e) => {
                self.set_status(Err(e));
                return;
            }
        };
        let active = platform::active(&self.root, &self.library.instances, &processes);
        self.memory.clear();
        if self.library.advanced && self.page == Page::Home {
            self.memory.extend(
                active
                    .values()
                    .filter_map(|&pid| platform::working_set(pid).map(|size| (pid, size))),
            );
        }
        self.clock.advance(&self.active, elapsed);
        if self.task.is_none() {
            let seconds = self.clock.flush(&mut self.library);
            self.stats.record(&seconds);
        }
        let stopped = self.active.keys().any(|id| !active.contains_key(id));
        self.active = active;
        if stopped {
            self.worlds.stale();
            self.stats.stale();
        }
        if self.task.is_none()
            && (stopped || (!self.active.is_empty() && self.last_save.elapsed().as_secs() >= 60))
        {
            self.last_save = now;
            if let Err(e) = self.library.save(&self.root) {
                self.set_status(Err(e));
            }
            // The page explains a history that cannot be written.
            let _ = self.stats.save();
        }
        let hold = self.library.high_power && !self.active.is_empty();
        if self.power != hold {
            if crate::tuning::power(hold) {
                self.power = hold;
            } else if hold {
                self.library.high_power = false;
                self.set_status(Err(anyhow::anyhow!(t(
                    "High performance mode is unavailable on this computer.",
                    "Mode haute performance indisponible sur cet ordinateur."
                ))));
            }
        }
    }

    fn protect_changes(&mut self) -> bool {
        if self.editor.as_ref().is_some_and(Editor::dirty)
            || self.patcher.as_ref().is_some_and(Patcher::dirty)
        {
            self.error = true;
            self.status = t(
                "Save or discard your changes before continuing.",
                "Enregistre ou annule tes changements avant de continuer.",
            )
            .into();
            return true;
        }
        false
    }

    fn navigate(&mut self, page: Page) {
        if self.protect_changes() {
            return;
        }
        self.editor = None;
        self.patcher = None;
        self.tuning_cache.clear();
        self.page = page;
        self.confirm = None;
        self.status.clear();
        self.error = false;
        self.servers.close_dialogs();
        match page {
            Page::Worlds => self.worlds.stale(),
            Page::Stats => self.stats.stale(),
            _ => {}
        }
        if page == Page::Create
            && !self.account.is_empty()
            && self
                .library
                .accounts
                .iter()
                .any(|a| a.id == self.account && !a.instance_id.is_empty())
        {
            self.account.clear();
        }
        if page == Page::Create && !self.library.advanced && self.name.is_empty() {
            self.name = self.library.suggested_name(&self.account);
        }
        if page == Page::Patcher {
            match Patcher::open(&self.root) {
                Ok(editor) => self.patcher = Some(editor),
                Err(e) => self.set_status(Err(e)),
            }
        }
        if page == Page::Detail
            && let Some(i) = &self.draft
        {
            self.profiles = editor::profiles(&self.root, i);
        }
        if (page == Page::Create || (page == Page::Detail && self.library.advanced))
            && self.sources.is_empty()
        {
            self.job(Job::Discover);
        }
        if page == Page::Modules {
            let item = self
                .library
                .instances
                .iter()
                .find(|i| i.id == self.current && !i.archived)
                .or_else(|| self.library.instances.iter().find(|i| !i.archived))
                .cloned();
            if let Some(i) = item {
                self.open_editor(&i, &i.profile);
            }
        }
    }

    fn open_editor(&mut self, i: &Instance, profile: &str) {
        if self.protect_changes() {
            return;
        }
        self.status.clear();
        self.current = i.id.clone();
        self.editor = None;
        if self.active.contains_key(&i.id) {
            return;
        }
        self.profiles = editor::profiles(&self.root, i);
        let name = if self.profiles.iter().any(|n| n == profile) {
            profile
        } else {
            "Global"
        };
        match Editor::open(&self.root, i, name) {
            Ok(e) => self.editor = Some(e),
            Err(e) => self.set_status(Err(e)),
        }
    }

    fn setup(&mut self, ctx: &Context, mut choices: Preferences) {
        let first = self.library.instances.is_empty()
            && (!self.library.welcome_done || self.page == Page::Create);
        let action = CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette(self.library.dark).bg)
                    .inner_margin(28),
            )
            .show(ctx, |ui| {
                if self.error {
                    ui.colored_label(colors(ui).warn, &self.status);
                }
                welcome::show(ui, &self.scene, &mut choices, first)
            })
            .inner;
        self.welcome = Some(choices);
        let Some(action) = action else {
            return;
        };
        let accepted = matches!(action, welcome::Action::Save);
        let fresh =
            first && !self.library.welcome_done && !self.root.join("launcher.json").is_file();
        if (accepted || first)
            && !self.commit(
                |lib| {
                    apply_setup(
                        lib,
                        accepted.then_some(choices),
                        crate::i18n::english(),
                        fresh,
                    );
                    Ok(())
                },
                "",
            )
        {
            return;
        }
        self.welcome = None;
        if first {
            self.navigate(if accepted { Page::Create } else { Page::Home });
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            icon(ui, self.mark.id());
            ui.label(RichText::new("Velyx").size(27.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if search(ui)
                    .on_hover_text(t(
                        "Quick search   ·   Ctrl + K",
                        "Recherche rapide   ·   Ctrl + K",
                    ))
                    .clicked()
                {
                    self.quick.toggle();
                }
            });
        });
        let pages = self.pages();
        // Below the smallest comfortable height, rows move closer together
        // instead of hiding the last one. The switches underneath need 164.
        let count = pages.len() as f32;
        let room = ui.available_height() - 164. - 44. * count;
        let gap = (room / (count + 2.)).clamp(-4., 9.);
        ui.add_space((room - gap * count).clamp(4., 30.));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = gap;
            for (page, label) in pages {
                let active = self.page == page
                    || page == Page::Home && matches!(self.page, Page::Create | Page::Detail);
                let row = match page {
                    Page::Servers => nav_page(ui, Glyph::Servers, label, active),
                    Page::Worlds => nav_page(ui, Glyph::Worlds, label, active),
                    Page::Stats => nav_page(ui, Glyph::Stats, label, active),
                    Page::Accounts => nav(ui, 1, label, active),
                    Page::Modules => nav(ui, 2, label, active),
                    Page::Patcher => nav(ui, 3, label, active),
                    Page::Settings => nav(ui, 4, label, active),
                    _ => nav(ui, 0, label, active),
                };
                if row.clicked() {
                    self.navigate(page);
                }
            }
        });
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let mut advanced = self.library.advanced;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                ui.spacing_mut().button_padding.x = 6.;
                for (value, label, hint) in [
                    (
                        false,
                        "Simple",
                        t("Essential settings", "Les réglages essentiels"),
                    ),
                    (
                        true,
                        t("Advanced", "Avancé"),
                        t(
                            "All modules, Patcher and Windows tools",
                            "Tous les modules, Patcher et les outils Windows",
                        ),
                    ),
                ] {
                    let chosen = value == advanced;
                    let c = colors(ui);
                    let text = RichText::new(label).color(if chosen { c.accent } else { c.muted });
                    if ui
                        .add_sized(
                            [86., 36.],
                            Button::new(text)
                                .selected(chosen)
                                .stroke(Stroke::NONE)
                                .corner_radius(10),
                        )
                        .on_hover_text(hint)
                        .clicked()
                    {
                        advanced = value;
                    }
                }
            });
            if advanced != self.library.advanced
                && !self.protect_changes()
                && self.commit(
                    |lib| {
                        lib.advanced = advanced;
                        Ok(())
                    },
                    "",
                )
            {
                if matches!(self.page, Page::Patcher | Page::Modules) {
                    self.navigate(Page::Modules);
                } else if self.page == Page::Detail && advanced && self.sources.is_empty() {
                    self.job(Job::Discover);
                }
            }
            ui.label(dim(ui, t("Interface mode", "Mode d’interface")).small());
            ui.separator();
            ui.horizontal(|ui| {
                let mut dark = self.library.dark;
                if toggle(ui, &mut dark, t("Dark mode", "Mode sombre")).changed() {
                    self.theme(dark);
                }
                ui.label(t("Dark mode", "Mode sombre"));
            });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                let color = if self.active.is_empty() {
                    colors(ui).muted
                } else {
                    colors(ui).accent
                };
                status_dot(ui, color);
                ui.label(match self.active.len() {
                    0 => t("No game running", "Jeu fermé").into(),
                    1 => t("1 game running", "1 jeu ouvert").into(),
                    n => crate::trf!("{n} games running", "{n} jeux ouverts"),
                });
            });
        });
    }

    fn pages(&self) -> Vec<(Page, &'static str)> {
        let mut list = vec![
            (Page::Home, t("Home", "Accueil")),
            (Page::Servers, t("Servers", "Serveurs")),
            (Page::Worlds, t("Worlds", "Mondes")),
            (Page::Modules, "Modules"),
            (Page::Stats, t("Play time", "Temps de jeu")),
            (Page::Accounts, t("Accounts", "Comptes")),
            (Page::Patcher, "Patcher"),
            (Page::Settings, t("Settings", "Paramètres")),
        ];
        list.retain(|(page, _)| self.library.advanced || *page != Page::Patcher);
        list
    }

    fn theme(&mut self, dark: bool) {
        if self.commit(
            |lib| {
                lib.dark = dark;
                Ok(())
            },
            "",
        ) {
            set_theme(&self.ctx, dark);
            self.scene = panorama(&self.ctx, dark);
        }
    }

    fn commands(&self) -> Vec<Item<Command>> {
        let item = |label: String, kind, value| Item { label, kind, value };
        let mut list = Vec::new();
        let mut games: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|i| !i.archived && !self.active.contains_key(&i.id))
            .collect();
        games.sort_by_key(|i| std::cmp::Reverse(i.last_played_ms));
        for i in games {
            list.push(item(
                crate::trf!("Play {}", "Jouer à {}", i.name),
                t("Instance", "Instance"),
                Command::Launch(i.id.clone()),
            ));
        }
        let games = Games {
            library: &self.library,
            active: &self.active,
        };
        if let Some((i, servers)) = self.servers.joinable(&games) {
            for s in servers {
                list.push(item(
                    crate::trf!("Join {}", "Rejoindre {}", s.name),
                    t("Server", "Serveur"),
                    Command::Join(i.id.clone(), s.clone()),
                ));
            }
        }
        for (page, label) in self.pages() {
            list.push(item(label.into(), "Page", Command::Page(page)));
        }
        list.push(item(
            t("New instance", "Nouvelle instance").into(),
            "Page",
            Command::Page(Page::Create),
        ));
        list.push(item(
            if self.library.dark {
                t("Switch to light mode", "Passer en mode clair")
            } else {
                t("Switch to dark mode", "Passer en mode sombre")
            }
            .into(),
            t("Setting", "Réglage"),
            Command::Theme,
        ));
        list
    }

    fn execute(&mut self, command: Command) {
        if !matches!(command, Command::Theme) && self.protect_changes() {
            return;
        }
        match command {
            Command::Page(page) => self.navigate(page),
            Command::Launch(id) => self.job(Job::Launch(vec![id])),
            Command::Join(instance, server) => self.job(Job::Join(instance, server)),
            Command::Theme => self.theme(!self.library.dark),
        }
    }

    fn on_servers(&mut self, event: Option<servers::Event>) {
        match event {
            None => {}
            Some(servers::Event::Join { instance, server }) => {
                self.job(Job::Join(instance, server));
            }
            Some(servers::Event::Status(result)) => self.set_status(result),
            Some(servers::Event::Create) => self.navigate(Page::Create),
            Some(servers::Event::Page) => self.navigate(Page::Servers),
        }
    }

    /// Two favourite servers and the last backup, under the banner.
    fn shortcuts(&mut self, ui: &mut Ui) {
        let shown = self.servers.list().len().min(HOME_SERVERS);
        let tiles = shown.max(1) as f32 + 1.;
        let gap = ui.spacing().item_spacing.x;
        let width = (ui.available_width() - gap * (tiles - 1.)) / tiles;
        let mut event = None;
        let mut page = None;
        ui.horizontal(|ui| {
            if shown == 0 {
                let (tile, _) = shortcut(
                    ui,
                    width,
                    Mark::Glyph(Glyph::Servers),
                    t("Favourite servers", "Serveurs favoris"),
                    t(
                        "Add one to join it in a click",
                        "Ajoute-en un pour le rejoindre en un clic",
                    ),
                    false,
                );
                if tile.clicked() {
                    page = Some(Page::Servers);
                }
            } else {
                let games = Games {
                    library: &self.library,
                    active: &self.active,
                };
                event = self.servers.tiles(ui, shown, width, &games);
            }
            let latest = self.worlds.latest();
            let (title, text) = match latest {
                Some((_, at)) => (
                    t("Last backup", "Dernière sauvegarde"),
                    worlds::capital(&when::describe(at)),
                ),
                None => (
                    t("My worlds", "Mes mondes"),
                    t("No backup yet", "Aucune sauvegarde").into(),
                ),
            };
            let (mut tile, _) =
                shortcut(ui, width, Mark::Glyph(Glyph::Worlds), title, &text, false);
            if let Some((name, _)) = latest {
                tile = tile.on_hover_text(name);
            }
            if tile.clicked() {
                page = Some(Page::Worlds);
            }
        });
        self.on_servers(event);
        if let Some(page) = page {
            self.navigate(page);
        }
    }

    fn home(&mut self, ui: &mut Ui) {
        let count = self
            .library
            .instances
            .iter()
            .filter(|i| !i.archived)
            .count();
        let single = count == 1 && !self.library.advanced && !self.archive;
        let subtitle = if self.library.advanced {
            let accounts = self.library.accounts.len();
            crate::trf!(
                "{count} instance{}    /    {accounts} account{}    /    {} running",
                "{count} instance{}    /    {accounts} compte{}    /    {} en jeu",
                plural(count),
                plural(accounts),
                self.active.len()
            )
        } else {
            match (count, self.active.len()) {
                (0, _) => t(
                    "Create your first instance to get started.",
                    "Crée ta première instance pour commencer.",
                )
                .into(),
                (1, 0) if single => {
                    let i = self.library.instances.iter().find(|i| !i.archived).unwrap();
                    if i.inject_velyx {
                        crate::trf!("Profile   ·   {}", "Profil   ·   {}", i.profile)
                    } else {
                        "Minecraft Bedrock".into()
                    }
                }
                (_, 0) => t(
                    "Choose one or more instances.",
                    "Choisis une ou plusieurs instances.",
                )
                .into(),
                (_, 1) => t("1 game running", "Une partie en cours").into(),
                (_, n) => crate::trf!("{n} games running", "{n} parties en cours"),
            }
        };
        // The last game played, or the only one, is one large button away.
        let next = self
            .library
            .instances
            .iter()
            .filter(|i| !i.archived && (count == 1 || i.last_played_ms > 0))
            .max_by_key(|i| i.last_played_ms)
            .filter(|_| self.active.is_empty())
            .map(|i| {
                let played = (i.last_played_ms > 0).then(|| {
                    let when = when::describe(i.last_played_ms);
                    crate::trf!("{}   ·   played {when}", "{}   ·   joué {when}", i.name)
                });
                (i.id.clone(), i.name.clone(), played)
            });
        let banner = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 154.));
        // The text stops where the landscape begins.
        let room = banner.width() * 0.4;
        let subtitle = match &next {
            Some((_, name, Some(played))) => {
                let line = |text: &str, width| elided(ui, text, 15., Color32::WHITE, width);
                if line(played, f32::INFINITY).size().x <= room {
                    played.clone()
                } else {
                    let short = line(name, room);
                    short.rows.first().map_or_else(String::new, |r| r.text())
                }
            }
            _ => subtitle,
        };
        horizon(
            ui,
            &self.scene,
            if count == 0 {
                t("Welcome to Velyx", "Bienvenue sur Velyx")
            } else if next.is_some() {
                t("Ready to play", "Prêt à jouer")
            } else {
                t("My instances", "Mes instances")
            },
            &subtitle,
        );
        if let Some((id, name, played)) = &next {
            let area =
                Rect::from_min_max(banner.max - vec2(250., 78.), banner.max - vec2(24., 24.));
            // A child, so the rows below keep starting under the banner.
            let mut over = ui.new_child(
                UiBuilder::new()
                    .max_rect(area)
                    .layout(Layout::right_to_left(Align::Max)),
            );
            over.spacing_mut().button_padding = vec2(26., 14.);
            over.style_mut()
                .text_styles
                .insert(TextStyle::Button, FontId::proportional(17.));
            let play = primary(&mut over, t("▶    Play", "▶    Jouer"));
            if play
                .on_hover_text(played.as_ref().unwrap_or(name))
                .clicked()
            {
                self.job(Job::Launch(vec![id.clone()]));
            }
        }
        if count > 0 {
            self.shortcuts(ui);
        }
        ui.add_space(4.);
        let has_archived = self.library.instances.iter().any(|i| i.archived);
        if !has_archived {
            self.archive = false;
        }
        let instances: Vec<_> = self
            .library
            .instances
            .iter()
            .filter(|i| i.archived == self.archive)
            .cloned()
            .collect();
        let ready: Vec<_> = instances
            .iter()
            .filter(|i| !self.active.contains_key(&i.id))
            .map(|i| i.id.clone())
            .collect();
        if count == 0 && !has_archived {
            ui.add_space(35.);
            ui.vertical_centered(|ui| {
                ui.heading(t("Set up your first game", "Prépare ta première partie"));
                ui.label(dim(
                    ui,
                    t(
                        "Choose a Bedrock installation and give your instance a name.",
                        "Choisis une installation Bedrock, puis donne un nom à ton instance.",
                    ),
                ));
                ui.label(dim(
                    ui,
                    t(
                        "You can link an account and customize modules before you play.",
                        "Tu pourras associer un compte et ajuster les modules avant de jouer.",
                    ),
                ));
                ui.add_space(14.);
                if primary(ui, t("+   Create an instance", "+   Créer une instance")).clicked() {
                    self.navigate(Page::Create);
                }
            });
            return;
        }
        let has_selection = !single && ready.iter().any(|id| self.selected.contains(id));
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding.x = 9.;
            if !self.archive && !single {
                let mut all =
                    !ready.is_empty() && ready.iter().all(|id| self.selected.contains(id));
                if ui
                    .add_enabled(
                        !ready.is_empty(),
                        Checkbox::new(&mut all, t("Select all", "Tout sélectionner")),
                    )
                    .changed()
                {
                    self.selected = if all {
                        ready.iter().cloned().collect()
                    } else {
                        BTreeSet::new()
                    };
                }
                let targets: Vec<_> = ready
                    .iter()
                    .filter(|id| self.selected.contains(*id))
                    .cloned()
                    .collect();
                let group = self.library.group_targets(&ready);
                if !targets.is_empty() {
                    if primary(
                        ui,
                        &crate::trf!(
                            "Launch selected ({})",
                            "Lancer la sélection ({})",
                            targets.len()
                        ),
                    )
                    .clicked()
                    {
                        self.job(Job::Launch(targets.clone()));
                    }
                    if targets.len() > 1 && targets != self.library.group {
                        let label = if self.library.group.is_empty() {
                            t("Pin", "Épingler")
                        } else {
                            t("Replace", "Remplacer")
                        };
                        if ui
                            .button(label)
                            .on_hover_text(t(
                                "Save this selection as a launch group",
                                "Mémoriser cette sélection comme groupe de lancement",
                            ))
                            .clicked()
                        {
                            self.commit(
                                |lib| {
                                    lib.group = targets;
                                    Ok(())
                                },
                                t(
                                    "Group pinned. You can now launch it with one click.",
                                    "Groupe épinglé. Tu pourras le relancer en un clic.",
                                ),
                            );
                            self.selected.clear();
                        }
                    }
                } else if !self.library.group.is_empty() {
                    let names = instances
                        .iter()
                        .filter(|i| group.contains(&i.id))
                        .map(|i| i.name.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if ui
                        .add_enabled(
                            !group.is_empty(),
                            Button::new(if group.is_empty() {
                                t("Group unavailable", "Groupe indisponible").to_string()
                            } else {
                                crate::trf!(
                                    "Launch group ({})",
                                    "Lancer mon groupe ({})",
                                    group.len()
                                )
                            }),
                        )
                        .on_hover_text(names)
                        .clicked()
                    {
                        self.job(Job::Launch(group));
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text(t("Unpin this group", "Détacher ce groupe"))
                        .clicked()
                    {
                        self.commit(
                            |lib| {
                                lib.group.clear();
                                Ok(())
                            },
                            t(
                                "Group unpinned. Your instances are still available.",
                                "Groupe détaché. Les instances sont conservées.",
                            ),
                        );
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if ui.available_width() < 260. && has_archived {
                    t("+   Add", "+   Ajouter")
                } else {
                    t("+   New instance", "+   Nouvelle instance")
                };
                if ui.button(label).clicked() {
                    self.navigate(Page::Create);
                }
                if has_archived
                    && ui
                        .button(if self.archive {
                            t("Back", "Retour")
                        } else {
                            t("Archive", "Archives")
                        })
                        .clicked()
                {
                    self.archive = !self.archive;
                }
            });
        });
        ui.add_space(4.);
        ScrollArea::vertical().id_salt("games").show(ui, |ui| {
            for i in instances {
                let running = self.active.get(&i.id).copied();
                let alias = self
                    .library
                    .account(&i.id)
                    .map(|a| a.label.clone());
                ui.push_id(&i.id, |ui| {
                    card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let mut checked = self.selected.contains(&i.id);
                            if !i.archived && !single
                                && ui
                                    .add_enabled(
                                        running.is_none(),
                                        Checkbox::without_text(&mut checked),
                                    )
                                    .changed()
                            {
                                if checked {
                                    self.selected.insert(i.id.clone());
                                } else {
                                    self.selected.remove(&i.id);
                                }
                            }
                            block(ui, &i.id);
                            ui.add_space(3.);
                            let w = (ui.available_width() - 305.).max(125.);
                            ui.allocate_ui_with_layout(
                                vec2(w, 50.),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.spacing_mut().item_spacing.y = 5.;
                                    ui.add(
                                        Label::new(RichText::new(&i.name).strong().size(18.))
                                            .truncate(),
                                    )
                                    .on_hover_text(&i.name);
                                    let label = if !self.library.advanced {
                                        match alias.as_deref() {
                                            Some(label) => format!("{label}   ·   Bedrock {}", i.game_version),
                                            None => format!("Bedrock {}", i.game_version),
                                        }
                                    } else {format!(
                                        "{}   ·   {}   ·   {}",
                                        alias.as_deref().unwrap_or(t("No account", "Sans compte")),
                                        if i.inject_velyx {
                                            &i.profile
                                        } else {
                                            "Vanilla"
                                        },
                                        i.game_version
                                    )};
                                    ui.add(Label::new(dim(ui, &label).size(13.)).truncate())
                                        .on_hover_text(label);
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if i.archived {
                                    if ui.button(t("Restore", "Restaurer")).clicked() {
                                        self.commit(
                                            |lib| {
                                                find_mut(lib, &i.id)?.archived = false;
                                                Ok(())
                                            },
                                            t("Instance restored.", "Instance restaurée."),
                                        );
                                    }
                                    return;
                                }
                                if let Some(pid) = running {
                                    let text = if !self.library.advanced {
                                        t("In game", "En jeu").into()
                                    } else if let Some(size) = self.memory.get(&pid) {
                                        crate::trf!("{} MiB", "{} Mio", size / 1_048_576)
                                    } else {
                                        format!("PID {pid}")
                                    };
                                    let hint = if self.memory.contains_key(&pid) {
                                        crate::trf!(
                                            "PID {pid} · Resident memory including shared pages",
                                            "PID {pid} · Mémoire résidente, pages partagées incluses"
                                        )
                                    } else {
                                        format!("PID {pid}")
                                    };
                                    ui.label(RichText::new(text).color(colors(ui).accent)).on_hover_text(hint);
                                    status_dot(ui,colors(ui).accent);
                                } else {
                                    let play = if has_selection || next.is_some() {
                                        ui.add_sized([100., 44.], Button::new(t("Play", "Jouer")))
                                    } else {
                                        primary(ui, t("  ▶    Play  ", "  ▶    Jouer  "))
                                    };
                                    if play.clicked() {
                                        self.job(Job::Launch(vec![i.id.clone()]));
                                    }
                                }
                                if ui.button(t("Manage", "Gérer")).clicked() {
                                    self.account = self
                                        .library
                                        .account(&i.id)
                                        .map(|a| a.id.clone())
                                        .unwrap_or_default();
                                    self.current = i.id.clone();
                                    self.draft = Some(i.clone());
                                    self.navigate(Page::Detail);
                                }
                                if self.library.advanced {ui.label(dim(ui, i.kind.label()).monospace().small());}
                            });
                        });
                    });
                });
            }
        });
    }

    /// The format of the chosen game files. Downloads are always GDK.
    fn chosen_kind(&self) -> Option<Kind> {
        if self.downloads.is_open() {
            self.downloads.choice().map(|_| Kind::Gdk)
        } else {
            self.sources.get(self.source).map(|s| s.kind)
        }
    }

    /// Whether the chosen version still has to be downloaded.
    fn to_download(&self) -> bool {
        self.downloads.is_open() && !self.downloads.ready()
    }

    fn install(&mut self, name: String, replace: Option<String>, account: String) {
        if self.downloads.is_open() {
            if let Some(version) = self.downloads.choice().cloned() {
                // The list of installed versions gets one more.
                self.sources.clear();
                self.job(Job::Download {
                    version,
                    name,
                    replace,
                    account,
                });
            }
        } else if let Some(source) = self.sources.get(self.source).cloned() {
            self.job(Job::Install {
                source,
                name,
                replace,
                account,
            });
        }
    }

    fn choose_source(&mut self, ui: &mut Ui) {
        ui.heading(t("Minecraft version", "Version de Minecraft"));
        ui.horizontal(|ui| {
            for (download, label) in [
                (false, t("Installed on this PC", "Installée sur ce PC")),
                (true, t("Download a version", "Télécharger une version")),
            ] {
                let tab = ui
                    .selectable_label(self.downloads.is_open() == download, label)
                    .on_hover_cursor(CursorIcon::PointingHand);
                if tab.has_focus() {
                    focus_ring(ui, tab.rect, 9);
                }
                if tab.clicked() && self.downloads.is_open() != download {
                    self.downloads.open(download);
                    self.confirm = None;
                    if !download && self.sources.is_empty() {
                        self.job(Job::Discover);
                    }
                }
            }
            if !self.downloads.is_open() && ui.button(t("Refresh", "Actualiser")).clicked() {
                self.job(Job::Discover);
            }
        });
        if self.downloads.is_open() {
            let mut event = self.downloads.show(ui);
            let preview = self.downloads.choice().is_some_and(|v| v.preview);
            event = self.downloads.account(ui, preview).or(event);
            self.on_downloads(event);
        } else {
            self.installed_source(ui);
        }
    }

    fn installed_source(&mut self, ui: &mut Ui) {
        if self.sources.is_empty() {
            ui.label(dim(
                ui,
                t(
                    "Velyx found no installed version. Choose the game folder or download a version.",
                    "Velyx n’a trouvé aucune version installée. Choisis le dossier du jeu ou télécharge une version.",
                ),
            ));
        } else {
            let label = |s: &Source| {
                if !self.library.advanced && self.sources.len() == 1 {
                    return format!("Minecraft Bedrock   ·   {}", s.version);
                }
                format!(
                    "{}  ·  {}  ·  {}",
                    s.version,
                    s.kind.label(),
                    s.path.display()
                )
            };
            ComboBox::from_id_salt("source")
                .width((ui.available_width() - 14.).max(200.))
                .wrap_mode(TextWrapMode::Truncate)
                .selected_text(
                    self.sources
                        .get(self.source)
                        .map(&label)
                        .unwrap_or_default(),
                )
                .show_ui(ui, |ui| {
                    for (n, s) in self.sources.iter().enumerate() {
                        ui.selectable_value(&mut self.source, n, label(s));
                    }
                });
        }
        let advanced = self.library.advanced;
        let empty = self.sources.is_empty();
        let mut manual = |ui: &mut Ui| {
            let mut selected = None;
            ui.horizontal_wrapped(|ui| {
                #[cfg(windows)]
                if ui
                    .button(t("Browse…", "Parcourir…"))
                    .on_hover_text(t(
                        "Select Minecraft.Windows.exe",
                        "Choisir Minecraft.Windows.exe",
                    ))
                    .clicked()
                {
                    match platform::choose_file(false) {
                        Ok(Some(exe)) => selected = exe.parent().map(PathBuf::from),
                        Ok(None) => {}
                        Err(e) => self.set_status(Err(e)),
                    }
                }
                let response = ui.add(
                    TextEdit::singleline(&mut self.manual)
                        .desired_width((ui.available_width() - 112.).max(96.))
                        .hint_text(t("Or paste a folder path", "Ou colle le chemin du dossier")),
                );
                if ui
                    .add_enabled(
                        !self.manual.trim().is_empty(),
                        Button::new(t("Use folder", "Utiliser")),
                    )
                    .clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                {
                    selected = Some(PathBuf::from(self.manual.trim().trim_matches('"')));
                }
            });
            if let Some(path) = selected {
                let result = (|| {
                    ensure!(
                        path.is_absolute(),
                        t(
                            "Enter the full folder path.",
                            "Saisis le chemin complet du dossier."
                        )
                    );
                    let source = files::inspect(&path)?;
                    if let Some(index) = self.sources.iter().position(|s| s.path == source.path) {
                        self.source = index;
                        self.sources[index] = source;
                    } else {
                        self.source = self.sources.len();
                        self.sources.push(source);
                    }
                    self.manual.clear();
                    Ok(t("Local version detected.", "Version locale détectée.").into())
                })();
                self.set_status(result);
            }
        };
        if advanced || empty {
            manual(ui);
        } else {
            ui.collapsing(
                t("Choose a different folder", "Choisir un autre dossier"),
                manual,
            );
        }
        if let Some(s) = self.sources.get(self.source) {
            match s.kind {
                Kind::Gdk => {
                    ui.label(dim(ui, t(
                        "GDK launches directly. Instances running under the same Windows user may share Xbox accounts and worlds.",
                        "GDK utilise le lancement direct. Les comptes Xbox et les mondes peuvent être partagés sous le même utilisateur Windows.",
                    )));
                }
                Kind::Uwp => {
                    ui.label(dim(ui, t(
                        "This UWP package gets its own Windows identity. Enable Developer Mode to register it.",
                        "Ce paquet UWP reçoit une identité Windows dédiée. Active le mode développeur pour l’enregistrer.",
                    )));
                }
            }
        }
    }

    fn account_combo(&mut self, ui: &mut Ui, id: &str) {
        let label = self
            .library
            .accounts
            .iter()
            .find(|a| a.id == self.account)
            .map(|a| a.label.as_str())
            .unwrap_or(t("No account", "Sans compte"));
        ComboBox::from_id_salt("bind")
            .width(210.)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.account,
                    String::new(),
                    t("No account", "Sans compte"),
                );
                for a in &self.library.accounts {
                    if a.instance_id.is_empty() || a.instance_id == id {
                        ui.selectable_value(&mut self.account, a.id.clone(), &a.label);
                    }
                }
            });
    }

    fn create(&mut self, ui: &mut Ui) {
        if self.library.instances.is_empty() && self.library.preferences.is_some() {
            ui.horizontal(|ui| {
                setup_progress(ui, 2);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(t("‹   Edit my profile", "‹   Modifier mon profil"))
                        .clicked()
                    {
                        self.welcome = self.library.preferences;
                        self.status.clear();
                        self.error = false;
                    }
                });
            });
            ui.heading(t("Set up your first game", "Prépare ta première partie"));
        } else {
            if ui
                .button(t("‹   My instances", "‹   Mes instances"))
                .clicked()
            {
                self.navigate(Page::Home);
            }
            ui.heading(t("New instance", "Nouvelle instance"));
        }
        ScrollArea::vertical().show(ui, |ui| {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(t("Instance name", "Nom de l’instance"));
                ui.add(
                    TextEdit::singleline(&mut self.name)
                        .char_limit(64)
                        .hint_text(t(
                            "For example, Survival with friends",
                            "Par exemple, Survie entre amis",
                        )),
                );
                if self
                    .library
                    .accounts
                    .iter()
                    .any(|a| a.instance_id.is_empty())
                {
                    ui.label(t("Linked account", "Compte associé"));
                    self.account_combo(ui, "");
                }
                ui.label(dim(
                    ui,
                    t(
                        "Sign in to Xbox in the game. You can add a label under Accounts.",
                        "Connecte-toi à Xbox dans le jeu. Tu pourras associer un nom dans Comptes.",
                    ),
                ));
                ui.separator();
                self.choose_source(ui);
                ui.separator();
                if let Some(p) = self.library.preferences {
                    ui.label(dim(
                        ui,
                        crate::trf!(
                            "Startup profile   ·   {}",
                            "Profil de démarrage   ·   {}",
                            p.label()
                        ),
                    ));
                }
                let can = !self.name.trim().is_empty() && self.chosen_kind().is_some();
                let label = if self.to_download() {
                    t("Download and create", "Télécharger et créer l’instance")
                } else {
                    t("Create instance", "Créer l’instance")
                };
                ui.add_enabled_ui(can, |ui| {
                    if primary(ui, label).clicked() {
                        self.install(self.name.clone(), None, self.account.clone());
                    }
                });
            });
        });
    }

    fn detail(&mut self, ui: &mut Ui) {
        let Some(mut item) = self.draft.take() else {
            return;
        };
        if ui
            .button(t("‹   My instances", "‹   Mes instances"))
            .clicked()
        {
            self.navigate(Page::Home);
        }
        let busy = self.active.contains_key(&item.id);
        if busy {
            ui.colored_label(
                colors(ui).warn,
                t(
                    "Close this instance to change its settings.",
                    "Ferme cette instance pour modifier ses réglages.",
                ),
            );
        }
        ui.add_enabled_ui(!busy, |ui| {
            ScrollArea::vertical().id_salt("detail").show(ui, |ui| {
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        block(ui, &item.id);
                        ui.vertical(|ui| {
                            ui.heading(&item.name);
                            ui.label(dim(ui, crate::trf!("{}   ·   {}   ·   {} min played", "{}   ·   {}   ·   {} min enregistrées", item.kind.label(), item.game_version, item.total_play_seconds / 60)));
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(t("Name", "Nom"));
                        ui.add(TextEdit::singleline(&mut item.name).char_limit(64).desired_width(200.));
                        ui.label(t("Account", "Compte"));
                        self.account_combo(ui, &item.id);
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.inject_velyx, t("Load Velyx in game", "Charger Velyx en jeu"));
                    });
                    if item.inject_velyx {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t("Startup profile", "Profil au lancement"));
                            profile_combo(ui, &mut item.profile, &self.profiles);
                            if let Some(p)=self.library.preferences
                                && ui.button(t(
                                    "Use my profile",
                                    "Utiliser mon profil",
                                )).on_hover_text(p.label()).clicked(){
                                let result=(||{
                                    ensure!(platform::pid(&self.root, &item, &platform::processes()?).is_none(),t(
                                        "Close this instance before changing the profile.",
                                        "Ferme cette instance avant de changer le profil.",
                                    ));
                                    item.profile=p.install(&self.root,&item)?;
                                    item.guided=true;
                                    self.profiles=editor::profiles(&self.root,&item);
                                    Ok(t(
                                        "Profile ready. Save to use it next time you launch.",
                                        "Profil prêt. Enregistre pour l’utiliser au prochain lancement.",
                                    ).into())
                                })(); self.set_status(result);
                            }
                        });
                    }
                    if item.kind == Kind::Gdk {
                        ui.label(dim(ui, t(
                            "GDK instances may share Xbox and Bedrock data. Use Accounts to open a separate Windows session.",
                            "Les données Xbox et Bedrock peuvent être communes aux instances GDK. Utilise Comptes pour ouvrir une session Windows distincte.",
                        )));
                    }
                    ui.horizontal(|ui| {
                        let save = primary(ui, t("Save", "Enregistrer")).clicked();
                        let edit = ui.button(t(
                            "Save and edit modules",
                            "Enregistrer et modifier les modules",
                        )).clicked();
                        if save || edit {
                            let account = self.account.clone();
                            item.name = item.name.trim().to_owned();
                            if self.commit(
                                |lib| {
                                    ensure!(!item.name.is_empty(), t("Enter a name.", "Nom manquant"));
                                    ensure!(!lib.instances.iter().any(|i| i.id != item.id && i.name.to_lowercase() == item.name.to_lowercase()), t(
                                        "This name is already in use.",
                                        "Nom déjà utilisé",
                                    ));
                                    let target = find_mut(lib, &item.id)?;
                                    target.profile.clone_from(&item.profile);
                                    target.guided=item.guided;
                                    target.name.clone_from(&item.name);
                                    target.inject_velyx = item.inject_velyx;
                                    lib.bind(&item.id, &account)
                                },
                                t("Instance saved.", "Instance enregistrée."),
                            ) {
                                if edit {
                                    self.navigate(Page::Modules);
                                } else {
                                    self.page = Page::Home;
                                }
                            }
                        }
                    });
                });
                if !self.library.advanced {
                    ui.label(dim(ui, t(
                        "Switch to Advanced mode to change versions, adjust graphics or archive this instance.",
                        "Le mode Avancé donne accès aux versions, aux graphismes et à l’archivage.",
                    )));
                    return;
                }
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading(t("Graphics", "Graphismes"));
                    ui.label(dim(ui, if item.kind == Kind::Gdk { t(
                        "GDK presets apply to shared data for this Windows user.",
                        "Les préréglages GDK s’appliquent aux données partagées de cet utilisateur Windows.",
                    ) } else { t(
                        "Velyx backs up this instance’s options.txt the first time you change a setting.",
                        "La première modification conserve une copie du fichier options.txt de cette instance.",
                    ) }));
                    ui.horizontal_wrapped(|ui| {
                        for (name, preset) in [("Performance", Preset::Fast), (t(
                            "Balanced",
                            "Équilibré",
                        ), Preset::Balanced), (t(
                            "Restore original",
                            "Restaurer l’original",
                        ), Preset::Restore)] {
                            if ui.button(name).clicked() {
                                self.set_status(options::apply(&self.root, &item, preset).map(|_| t(
                                    "Graphics settings saved.",
                                    "Options graphiques enregistrées.",
                                ).into()));
                            }
                        }
                    });
                    if ui.button(t(
                        "Apply Patcher’s reduced camera motion settings",
                        "Réduire les mouvements de caméra selon Patcher",
                    )).on_hover_text(t(
                        "Disables view bobbing or camera shake if enabled in Patcher and supported by options.txt.",
                        "Désactive le balancement ou les secousses si le réglage correspondant est actif dans Patcher et présent dans options.txt.",
                    )).clicked(){
                        self.set_status(options::from_patcher(&self.root, &item).map(|_| t(
                            "Camera settings saved.",
                            "Options de caméra enregistrées.",
                        ).into()));
                    }
                    let key = if item.kind == Kind::Uwp { format!("{}!{}", item.package_family_name, item.application_id) } else { item.dir(&self.root).join(files::GAME).to_string_lossy().to_string() };
                    self.tuning(ui, &key, t("Use the high-performance GPU", "Utiliser le GPU haute performance"));
                });
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.choose_source(ui);
                    let kind = self.chosen_kind();
                    let fits = kind == Some(item.kind);
                    if kind.is_some() && !fits {
                        ui.label(dim(ui, t(
                            "Create a separate instance to switch between UWP and GDK.",
                            "Crée une instance distincte pour changer de format UWP ou GDK.",
                        )));
                    }
                    let label = if self.to_download() {
                        t("Download and change version", "Télécharger et changer de version")
                    } else {
                        t("Change version", "Changer de version")
                    };
                    if ui.add_enabled(fits, Button::new(label)).clicked() {
                        self.confirm = Some("replace".into());
                    }
                    if fits && self.confirm.as_deref() == Some("replace") {
                        ui.colored_label(colors(ui).warn, t(
                            "This will replace your game files. Back up your worlds before changing versions.",
                            "Les fichiers du jeu seront remplacés. Sauvegarde tes mondes avant un changement de version.",
                        ));
                        if ui.button(t("Confirm replacement", "Confirmer le remplacement")).clicked() {
                            self.install(item.name.clone(), Some(item.id.clone()), String::new());
                            self.confirm = None;
                        }
                    }
                });
                ui.label(dim(ui, item.dir(&self.root).display().to_string()).small());
                let profile_path = item.client(&self.root);
                ui.label(dim(ui, crate::trf!("Profiles and logs  ·  {}", "Profils et journaux  ·  {}", profile_path.display())).small());
                if profile_path.is_dir() && ui.button(t(
                    "Open client files",
                    "Ouvrir les fichiers du client",
                )).clicked() {
                    self.set_status(std::process::Command::new("explorer.exe").arg(profile_path).spawn().map(|_| t(
                        "Folder opened.",
                        "Dossier ouvert.",
                    ).into()).map_err(Into::into));
                }
                if ui.button(t("Archive and keep files", "Archiver sans supprimer les fichiers")).clicked()
                    && self.commit(
                        |lib| {
                            find_mut(lib, &item.id)?.archived = true;
                            lib.bind(&item.id, "")
                        },
                        t(
                            "Instance archived. Your files are safe.",
                            "Instance archivée. Les fichiers sont conservés.",
                        ),
                    )
                {
                    self.page = Page::Home;
                    self.selected.remove(&item.id);
                }
            });
        });
        self.draft = Some(item);
    }

    fn accounts(&mut self, ui: &mut Ui) {
        ui.heading(t("Accounts", "Comptes"));
        ui.label(dim(ui, t(
            "Give your accounts labels so you can tell them apart. Sign in to Xbox in Minecraft.",
            "Donne un nom à tes comptes pour t’y retrouver. La connexion Xbox se fait dans Minecraft.",
        )));
        ScrollArea::vertical().id_salt("accounts").show(ui, |ui| {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("Microsoft account   ·   Downloads", "Compte Microsoft   ·   Téléchargements"));
                let event = self.downloads.account(ui, false);
                self.on_downloads(event);
            });
            ui.add_space(6.);
            self.session_panel(ui);
            ui.heading(t("Account labels", "Mes repères"));
            ui.horizontal(|ui| {
                let resp = ui.add(TextEdit::singleline(&mut self.alias).char_limit(48).hint_text(t(
                    "Account name",
                    "Nom du compte",
                )));
                if primary(ui, t(
                    "+   Add",
                    "+   Ajouter",
                )).clicked() || (resp.lost_focus() && ui.input(|k| k.key_pressed(Key::Enter))) {
                    let name = self.alias.clone();
                    if self.commit(|lib| lib.add_account(&name).map(|_| ()), t(
                        "Account added. Create an instance or select Edit to link an existing one.",
                        "Compte ajouté. Crée une instance ou choisis Modifier pour en associer une.",
                    )) {
                        self.alias.clear();
                    }
                }
            });
            for a in self.library.accounts.clone() {
                ui.push_id(&a.id, |ui| {
                    card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let label = |lib: &Library, id: &str| lib.instances.iter().find(|i| i.id == id).map(|i| i.name.clone()).unwrap_or(t(
                            "No instance",
                            "Aucune instance",
                        ).into());
                        let mut edit = self.edit_account.clone().filter(|v| v.id == a.id);
                        if let Some(ref mut data) = edit {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(t("Name", "Nom"));
                                ui.add(TextEdit::singleline(&mut data.label).desired_width(150.).char_limit(48));
                                ui.label("Gamertag");
                                ui.add(TextEdit::singleline(&mut data.gamertag).desired_width(150.).char_limit(48));
                                let mut value = accent(&data.color);
                                if ui.color_edit_button_srgb(&mut value).changed() {
                                    data.color = format!("#{:02X}{:02X}{:02X}", value[0], value[1], value[2]);
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ComboBox::from_id_salt("account-instance").selected_text(label(&self.library, &data.instance_id)).show_ui(ui, |ui| {
                                    ui.selectable_value(&mut data.instance_id, String::new(), t(
                                        "No instance",
                                        "Aucune instance",
                                    ));
                                    for i in self.library.instances.iter().filter(|i| !i.archived) {
                                        if self.library.account(&i.id).is_none_or(|b| b.id == a.id) {
                                            ui.selectable_value(&mut data.instance_id, i.id.clone(), &i.name);
                                        }
                                    }
                                });
                                ui.add(TextEdit::singleline(&mut data.note).hint_text(t(
                                    "Optional note",
                                    "Note facultative",
                                )));
                            });
                            self.edit_account = Some(data.clone());
                            ui.horizontal(|ui| {
                                if primary(ui, t("Save", "Enregistrer")).clicked() {
                                    data.label = data.label.trim().into();
                                    if self.commit(
                                        |lib| {
                                            ensure!(!data.label.is_empty() && !lib.accounts.iter().any(|b| b.id != a.id && b.label.to_lowercase() == data.label.to_lowercase()), t(
                                                "Enter a unique name.",
                                                "Nom vide ou déjà utilisé",
                                            ));
                                            let target = lib.accounts.iter_mut().find(|b| b.id == a.id).context(t(
                                                "Unknown account",
                                                "Compte inconnu",
                                            ))?;
                                            data.last_used_ms = target.last_used_ms;
                                            data.total_play_seconds = target.total_play_seconds;
                                            *target = data.clone();
                                            if !data.instance_id.is_empty() {
                                                lib.bind(&data.instance_id, &a.id)?;
                                            }
                                            Ok(())
                                        },
                                        t("Account saved.", "Compte enregistré."),
                                    ) {
                                        self.edit_account = None;
                                    }
                                }
                                if ui.button(t("Cancel", "Annuler")).clicked() {
                                    self.edit_account = None;
                                }
                                if ui.button(if self.confirm.as_ref() == Some(&a.id) { t(
                                    "Confirm label removal",
                                    "Confirmer la suppression du libellé",
                                ) } else { t(
                                    "Remove",
                                    "Supprimer",
                                ) }).clicked() {
                                    if self.confirm.as_ref() == Some(&a.id) {
                                        self.commit(
                                            |lib| {
                                                lib.accounts.retain(|v| v.id != a.id);
                                                Ok(())
                                            },
                                            t(
                                                "Label removed. You’re still signed in to Xbox.",
                                                "Libellé supprimé. La connexion Xbox reste en place.",
                                            ),
                                        );
                                        self.edit_account = None;
                                        if self.account == a.id {
                                            self.account.clear();
                                        }
                                    } else {
                                        self.confirm = Some(a.id.clone());
                                    }
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                let [r, g, b] = accent(&a.color);
                                status_dot(ui, Color32::from_rgb(r, g, b));
                                let title = if a.gamertag.is_empty() {
                                    a.label.clone()
                                } else {
                                    format!("{}   ·   {}", a.label, a.gamertag)
                                };
                                let info = crate::trf!("{}   ·   {} min played", "{}   ·   {} min enregistrées", label(&self.library, &a.instance_id), a.total_play_seconds / 60);
                                ui.allocate_ui_with_layout(vec2(ui.available_width() - 230., 48.), Layout::top_down(Align::Min), |ui| {
                                    ui.add(Label::new(RichText::new(&title).strong()).truncate()).on_hover_text(title);
                                    ui.add(Label::new(dim(ui, &info)).truncate()).on_hover_text(info);
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button(t("Edit", "Modifier")).clicked() {
                                        self.edit_account = Some(a.clone());
                                        self.confirm = None;
                                    }
                                    if a.instance_id.is_empty() {
                                        if ui.button("+   Instance").clicked() {
                                            self.account.clone_from(&a.id);
                                            self.name = self.library.suggested_name(&a.id);
                                            self.navigate(Page::Create);
                                        }
                                    } else if !self.active.contains_key(&a.instance_id) && primary(ui, t(
                                        "▶   Play",
                                        "▶   Jouer",
                                    )).clicked() {
                                        self.job(Job::Launch(vec![a.instance_id.clone()]));
                                    }
                                });
                            });
                        }
                    });
                });
            }
            ui.add_space(8.);
        });
    }

    fn session_panel(&mut self, ui: &mut Ui) {
        use crate::sessions;
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.heading(t("Multiple Xbox accounts", "Jouer à plusieurs   ·   Xbox"));
            ui.label(dim(ui, t(
                "Use one instance per Windows user. Sign in to a different Xbox account in each game and check the gamertags.",
                "Une instance par utilisateur Windows. Connecte un compte Xbox différent dans chaque jeu et vérifie les gamertags.",
            )));
            let label = self.library.instances.iter().find(|i| i.id==self.session_instance && !i.archived && i.kind==Kind::Gdk)
                .map(|i|i.name.clone()).unwrap_or_else(|| t("No instance", "Aucune instance").into());
            ui.horizontal_wrapped(|ui| {
                ui.label(t("My instance", "Mon instance"));
                ComboBox::from_id_salt("session-choice").width(185.).selected_text(label).show_ui(ui,|ui|{
                    ui.selectable_value(&mut self.session_instance, String::new(), t(
                        "No instance",
                        "Aucune instance",
                    ));
                    for i in self.library.instances.iter().filter(|i| i.kind==Kind::Gdk && !i.archived) {
                        ui.selectable_value(&mut self.session_instance,i.id.clone(),format!("{} · {}",i.name,i.game_version));
                    }
                });
                let saved = self.library.session_instance == self.session_instance && self.library.session_users == self.session_users;
                if ui.add_enabled(!saved, Button::new(t("Save", "Enregistrer"))).clicked() {
                    let users = self.session_users.trim().to_owned();
                    let id = self.session_instance.clone();
                    if self.commit(|lib| {
                        sessions::names(&users)?;
                        lib.session_users.clone_from(&users);
                        lib.session_instance = id;
                        if !lib.session_instance.is_empty() { sessions::selected(lib)?; }
                        Ok(())
                    }, t(
                        "Preferences saved for this Windows user.",
                        "Préférences enregistrées pour cet utilisateur Windows.",
                    )) {
                        self.session_users = users;
                    }
                }
                let ready = saved && sessions::selected(&self.library).is_ok() && !self.session_users.trim().is_empty();
                ui.add_enabled_ui(ready, |ui| {
                    if primary(ui, t("Launch together", "Lancer ensemble")).clicked() { self.job(Job::Sessions); }
                });
            });
            ui.collapsing(t("Set up other Windows users", "Configurer les autres utilisateurs Windows"), |ui| {
                ui.label(t(
                    "1. Put Velyx.exe in a trusted folder that both users can access. Use standard Windows accounts.",
                    "1. Place Velyx.exe dans un dossier de confiance accessible aux deux utilisateurs. Utilise des comptes Windows standard.",
                ));
                ui.label(t(
                    "2. Enter one username per line. Windows will ask for each password in a separate window.",
                    "2. Saisis un utilisateur par ligne. Windows demandera son mot de passe dans une fenêtre séparée.",
                ));
                ui.add(TextEdit::multiline(&mut self.session_users).hint_text(t(r"PC\user", r"PC\utilisateur")).desired_rows(2).char_limit(780));
                if let Ok(users) = sessions::names(&self.session_users) {
                    let users:Vec<_> = users.into_iter().map(str::to_owned).collect();
                    ui.horizontal_wrapped(|ui| {
                        for user in users {
                            if ui.button(crate::trf!("Set up {user}", "Préparer {user}")).clicked() {
                                self.set_status(platform::other_user(&user, "").map(|_| t(
                                    "Follow the Windows prompts. Velyx never receives your password.",
                                    "Suis les indications de Windows. Velyx ne reçoit aucun mot de passe.",
                                ).into()));
                            }
                        }
                    });
                }
                ui.label(t(
                    "3. In each launcher, create a GDK instance, select it here and save. Close the other launchers before selecting Launch together.",
                    "3. Dans chaque Velyx, crée une instance GDK, sélectionne-la ici et enregistre. Ferme les autres lanceurs avant de lancer ensemble.",
                ));
                ui.label(dim(ui, t(
                    "If Gaming Services rejects the sign-in, sign in to Windows directly. Never open the same world twice.",
                    "Si Gaming Services refuse la connexion, ouvre une session Windows complète. Ne charge jamais le même monde deux fois.",
                )));
            });
        });
        ui.add_space(6.);
    }

    fn modules(&mut self, ui: &mut Ui) {
        let Some(i) = self
            .library
            .instances
            .iter()
            .find(|i| i.id == self.current && !i.archived)
            .cloned()
        else {
            ui.heading("Modules");
            ui.label(t(
                "Create an instance before assigning a profile.",
                "Crée d’abord une instance pour lui attribuer un profil.",
            ));
            if primary(ui, t("Create an instance", "Créer une instance")).clicked() {
                self.navigate(Page::Create);
            }
            return;
        };
        let mut selected = i.id.clone();
        let mut profile = self
            .editor
            .as_ref()
            .map(|e| e.profile.clone())
            .unwrap_or_else(|| i.profile.clone());
        let before = profile.clone();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Modules");
            ComboBox::from_id_salt("item")
                .width(165.)
                .wrap_mode(TextWrapMode::Truncate)
                .selected_text(&i.name)
                .show_ui(ui, |ui| {
                    for row in self.library.instances.iter().filter(|i| !i.archived) {
                        ui.selectable_value(&mut selected, row.id.clone(), &row.name);
                    }
                });
            if self.library.advanced {
                profile_combo(ui, &mut profile, &self.profiles);
            }
            if !self.active.contains_key(&i.id)
                && let Some(editor) = self.editor.as_mut()
                && let Some(result) = editor.shaders(ui)
            {
                self.set_status(result);
            }
            if let Some(editor) = self.editor.as_mut().filter(|e| e.dirty()) {
                if ui
                    .button(t("Discard changes", "Annuler les changements"))
                    .clicked()
                {
                    editor.discard();
                    self.status.clear();
                }
            } else if (self.library.advanced || self.editor.is_none())
                && ui.button(t("Reload", "Recharger")).clicked()
            {
                self.open_editor(&i, &profile);
            }
        });
        if selected != i.id {
            if let Some(next) = self
                .library
                .instances
                .iter()
                .find(|j| j.id == selected)
                .cloned()
            {
                self.open_editor(&next, &next.profile);
            }
            return;
        }
        if before != profile {
            self.open_editor(&i, &profile);
        }
        if self.active.contains_key(&i.id) {
            ui.label(t(
                "This instance is running. Press Insert in game or close it to edit this profile.",
                "Instance ouverte. Utilise Inser dans le jeu ou ferme-le pour modifier ce profil.",
            ));
            return;
        }
        if !i.inject_velyx {
            ui.colored_label(
                colors(ui).warn,
                t(
                    "Velyx is disabled in this instance’s settings.",
                    "Le chargement du client est désactivé dans les réglages de cette instance.",
                ),
            );
        }
        if !self.library.advanced {
            if let Some(editor) = &mut self.editor
                && let Some(result) = editor.simple(ui, &self.root, &i)
            {
                self.set_status(result);
            }
            return;
        }
        let key = i
            .game_version
            .split('.')
            .take(2)
            .collect::<Vec<_>>()
            .join(".");
        let has_compat = catalog::supported(&i.game_version)
            && (option_env!("VELYX_COMPAT").is_some_and(|p| !p.is_empty())
                || self.root.join("assets/compat/1.26.json").is_file());
        if !has_compat
            && !self
                .root
                .join("assets/signatures")
                .join(format!("{key}.json"))
                .is_file()
            && !i
                .client(&self.root)
                .join("config/signatures.json")
                .is_file()
        {
            ui.label(dim(ui, crate::trf!(
                "Pack {key} is missing. Modules that read game data will have limited functionality.",
                "Pack {key} absent. Les modules qui lisent le jeu auront des fonctions limitées."
            )));
        }
        if let Some(editor) = &mut self.editor
            && let Some(result) = editor.show(ui, &self.root, &i)
        {
            if !self.profiles.contains(&editor.profile) {
                self.profiles.push(editor.profile.clone());
            }
            self.set_status(result);
        }
    }

    fn tuning(&mut self, ui: &mut Ui, key: &str, label: &str) {
        if let Some(mut state) = *self
            .tuning_cache
            .entry(key.to_owned())
            .or_insert_with(|| crate::tuning::tuning(key, None).ok())
            && ui.checkbox(&mut state, label).changed()
        {
            self.tuning_cache.remove(key);
            self.set_status(
                crate::tuning::tuning(key, Some(state))
                    .map(|_| t("Windows setting updated.", "Réglage Windows modifié.").into()),
            );
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.heading(t("Settings", "Paramètres"));
        ScrollArea::vertical().id_salt("settings-main").show(ui, |ui| {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(key) = language_picker(
                    ui,
                    t("Launcher language", "Langue du lanceur"),
                    &self.library.launcher_language,
                ) && self.commit(
                    |lib| {
                        lib.launcher_language = key.into();
                        Ok(())
                    },
                    "",
                ) {
                    crate::i18n::set_english(key == "en");
                    ui.ctx().request_discard("Language changed");
                }
            });
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("Profile for new instances", "Profil des nouvelles instances"));
                ui.horizontal_wrapped(|ui| {
                    let profile = self.library.preferences
                        .map(Preferences::label)
                        .unwrap_or_else(|| "Global".to_owned());
                    ui.strong(profile);
                    if ui.button(t("Choose my profile", "Choisir mon profil")).clicked() {
                        self.error = false;
                        self.welcome = Some(Preferences::suggest(&self.library));
                    }
                    if self.library.preferences.is_some()
                        && ui.button(t("Reset to Global", "Revenir à Global")).clicked()
                    {
                        self.commit(
                            |lib| {
                                lib.preferences = None;
                                Ok(())
                            },
                            t(
                                "New instances will use the Global profile.",
                                "Profil Global sélectionné pour les prochaines instances.",
                            ),
                        );
                    }
                });
                ui.label(dim(ui, t(
                    "For an existing instance, select Manage, then Use my profile.",
                    "Pour une instance existante, choisis Gérer puis Utiliser mon profil.",
                )));
            });
            if self.library.advanced {
                card(ui).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading(t("Launch", "Lancement"));
                    let mut timeout = self.library.launch_timeout;
                    if ui.add(Slider::new(&mut timeout, 10..=120).suffix(" s").text(t(
                        "Launch timeout",
                        "Délai avant de signaler un échec",
                    ))).changed() {
                        self.commit(
                            |l| {
                                l.launch_timeout = timeout;
                                Ok(())
                            },
                            t("Timeout saved.", "Délai enregistré."),
                        );
                    }
                    let mut copy = self.library.copy_files;
                    if ui.checkbox(&mut copy, t(
                        "Copy all files for new installations",
                        "Copier tous les fichiers pour les nouvelles installations",
                    )).changed() {
                        self.commit(
                            |l| {
                                l.copy_files = copy;
                                Ok(())
                            },
                            t("Copy preference saved.", "Mode de copie enregistré."),
                        );
                    }
                    ui.label(dim(ui, t(
                        "Otherwise, Velyx uses hard links for compatible assets and copies configuration files and executables.",
                        "Sinon, Velyx utilise des liens physiques pour les ressources compatibles et copie les fichiers de configuration et les exécutables.",
                    )));
                    let mut power = self.library.high_power;
                    if ui.checkbox(&mut power, t(
                        "Use high performance mode while playing",
                        "Mode haute performance pendant le jeu",
                    )).changed() {
                        self.commit(
                            |l| {
                                l.high_power = power;
                                Ok(())
                            },
                            t("Power preference saved.", "Préférence d’alimentation enregistrée."),
                        );
                    }
                    self.tuning(ui, "", t(
                        "Record in the background with Xbox Game Bar",
                        "Enregistrement Xbox Game Bar en arrière-plan",
                    ));
                });
            }
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("In-game client", "Client en jeu"));
                if let Some(key) = language_picker(
                    ui,
                    t("Language for new profiles", "Langue des nouveaux profils"),
                    &self.library.language,
                ) {
                    self.commit(
                        |lib| {
                            lib.language = key.into();
                            Ok(())
                        },
                        t("Default language saved.", "Langue par défaut enregistrée."),
                    );
                }
                ui.label(dim(ui, t(
                    "Press Insert to open the menu, Ctrl + K to search and F6 to edit the HUD. You can change these shortcuts in game.",
                    "Inser ouvre le menu. Ctrl + K lance la recherche et F6 ouvre l’éditeur du HUD. Ces raccourcis sont modifiables dans le jeu.",
                )));
                ui.separator();
                if !self.library.advanced {
                    ui.label(dim(ui, t(
                        "Switch to Advanced mode for Windows settings and client files.",
                        "Le mode Avancé donne accès aux options Windows et aux fichiers du client.",
                    )));
                    return;
                }
                ui.label(t("Velyx folder", "Dossier Velyx"));
                ui.label(RichText::new(self.root.display().to_string()).monospace().small());
                ui.label(dim(ui, t(
                    "Place version signatures in assets/signatures. Select Manage to find each instance’s profiles and logs.",
                    "Les signatures de version se placent dans assets/signatures. Le dossier des profils et journaux est indiqué dans Gérer pour chaque instance.",
                )));
                if ui.button(t("Open folder", "Ouvrir le dossier")).clicked() {
                    self.set_status(std::process::Command::new("explorer.exe").arg(&self.root).spawn().map(|_| t(
                        "Folder opened.",
                        "Dossier ouvert.",
                    ).into()).map_err(Into::into));
                }
            });
        });
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive();
        let home = self.page == Page::Home && self.welcome.is_none();
        let shown = match self.page {
            Page::Servers => usize::MAX,
            Page::Home if home => HOME_SERVERS,
            _ => 0,
        };
        self.servers.tick(ctx, shown);
        if home || self.page == Page::Worlds {
            self.worlds.tick(ctx, &self.library, !home);
        }
        if self.page == Page::Stats {
            let playing = !self.active.is_empty();
            self.stats.tick(ctx, &self.root, &self.library, playing);
        }
        if self.welcome.is_none() {
            let versions = self.downloads.is_open()
                && (self.page == Page::Create
                    || self.page == Page::Detail && self.library.advanced);
            let account = versions || self.page == Page::Accounts;
            self.downloads.tick(ctx, versions, account);
        }
        let interval = if self.active.is_empty() && self.task.is_none() {
            3000
        } else {
            1000
        };
        if self.last_scan.elapsed() >= Duration::from_millis(interval) {
            self.scan();
        }
        if let Some(result) = self.editor.as_mut().and_then(Editor::poll_shader) {
            self.set_status(result);
        }
        let busy = self.task.is_some() || self.editor.as_ref().is_some_and(|e| e.picker.busy());
        if ctx.input(|i| i.viewport().close_requested()) && (busy || self.protect_changes()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.closing |= self.stop();
        }
        ctx.request_repaint_after(Duration::from_millis(if busy { 100 } else { interval }));
        if let Some(choices) = self.welcome {
            self.setup(ctx, choices);
            return;
        }
        let shortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
        if ctx.input_mut(|i| i.consume_shortcut(&shortcut)) && !busy {
            self.quick.toggle();
        }
        if self.quick.is_open()
            && !busy
            && let Some(command) = self.quick.show(ctx, self.commands())
        {
            self.execute(command);
        }
        SidePanel::left("sidebar")
            .exact_width(206.)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(palette(self.library.dark).panel)
                    .inner_margin(Margin::symmetric(16, 25)),
            )
            .show(ctx, |ui| {
                if busy {
                    ui.disable();
                }
                self.sidebar(ui);
            });
        if !self.status.is_empty() {
            TopBottomPanel::bottom("status")
                .frame(
                    Frame::new()
                        .fill(palette(self.library.dark).panel)
                        .inner_margin(Margin::symmetric(19, 12)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if busy {
                            ui.spinner();
                        } else if ui
                            .add_sized([36., 36.], Button::new("×"))
                            .on_hover_text(t("Close", "Fermer"))
                            .clicked()
                        {
                            self.status.clear();
                        }
                        let stoppable = self.cancel.is_some();
                        let width = ui.available_width() - if stoppable { 110. } else { 0. };
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ScrollArea::vertical().max_height(90.).show(ui, |ui| {
                                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                                ui.colored_label(
                                    if self.error {
                                        colors(ui).warn
                                    } else if busy {
                                        colors(ui).text
                                    } else {
                                        colors(ui).accent
                                    },
                                    &self.status,
                                );
                            });
                            if let Some(part) = self.progress {
                                let bar = ProgressBar::new(part)
                                    .desired_height(6.)
                                    .fill(colors(ui).accent);
                                ui.add(bar);
                            }
                        });
                        if stoppable {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let button = Button::new(t("Cancel", "Annuler"));
                                if ui.add_enabled(!self.stopping(), button).clicked() {
                                    self.stop();
                                }
                            });
                        }
                    });
                });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(palette(self.library.dark).bg).inner_margin(26))
            .show(ctx, |ui| {
                if busy {
                    ui.disable();
                }
                match self.page {
                    Page::Home => self.home(ui),
                    Page::Servers => {
                        let games = Games {
                            library: &self.library,
                            active: &self.active,
                        };
                        let event = self.servers.show(ui, &games);
                        self.on_servers(event);
                    }
                    Page::Worlds => {
                        let playing = !self.active.is_empty();
                        match self.worlds.show(ui, &self.library, playing) {
                            None => {}
                            Some(worlds::Event::Run(task)) => self.job(Job::Worlds(task)),
                            Some(worlds::Event::Status(result)) => self.set_status(result),
                            Some(worlds::Event::Create) => self.navigate(Page::Create),
                        }
                    }
                    Page::Stats => {
                        if let Some(problem) = self.stats.show(ui) {
                            self.set_status(Err(problem));
                        }
                    }
                    Page::Accounts => self.accounts(ui),
                    Page::Modules => self.modules(ui),
                    Page::Settings => self.settings(ui),
                    Page::Patcher => {
                        if let Some(editor) = &mut self.patcher {
                            if let Some(result) = editor.show(ui) { self.set_status(result); }
                        } else {
                            ui.heading("Patcher");
                            ui.label(t(
                                "Unable to read the settings. Check the configuration file before continuing.",
                                "Impossible de lire la configuration. Vérifie le fichier avant de continuer.",
                            ));
                            if ui.button(t("Try again", "Réessayer")).clicked(){self.navigate(Page::Patcher);}
                        }
                    }
                    Page::Create => self.create(ui),
                    Page::Detail => self.detail(ui),
                }
            });
    }
}
impl Drop for Launcher {
    fn drop(&mut self) {
        if self.power {
            crate::tuning::power(false);
        }
        if !self.active.is_empty() && self.task.is_none() {
            let _ = self.library.save(&self.root);
            let _ = self.stats.save();
        }
    }
}

// Keep the remainder when polling is slower than the nominal one second.
// Jobs return their own library snapshot, so accumulate separately until then.
#[derive(Default)]
struct SessionClock(BTreeMap<String, Duration>);
impl SessionClock {
    fn advance(&mut self, previous: &BTreeMap<String, u32>, elapsed: Duration) {
        for id in previous.keys() {
            *self.0.entry(id.clone()).or_default() += elapsed;
        }
    }

    /// Returns the whole seconds added to each instance.
    fn flush(&mut self, lib: &mut Library) -> Vec<(String, u64)> {
        let mut added = Vec::new();
        for (id, elapsed) in &mut self.0 {
            let seconds = elapsed.as_secs();
            if seconds == 0 {
                continue;
            }
            *elapsed -= Duration::from_secs(seconds);
            if let Some(i) = lib.instances.iter_mut().find(|i| i.id == *id) {
                i.total_play_seconds = i.total_play_seconds.saturating_add(seconds);
                added.push((id.clone(), seconds));
            }
            if let Some(a) = lib.accounts.iter_mut().find(|a| a.instance_id == *id) {
                a.total_play_seconds = a.total_play_seconds.saturating_add(seconds);
            }
        }
        added
    }
}

fn apply_setup(lib: &mut Library, profile: Option<Preferences>, english: bool, fresh: bool) {
    lib.launcher_language = if english { "en" } else { "fr" }.into();
    // Returning to setup or upgrading an older library must preserve the game language.
    if fresh {
        lib.language.clone_from(&lib.launcher_language);
    }
    lib.welcome_done = true;
    if profile.is_some() {
        lib.preferences = profile;
    }
}

fn language_picker(ui: &mut Ui, title: &str, current: &str) -> Option<&'static str> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(title);
        for (key, label) in [("fr", "Français"), ("en", "English")] {
            let response = ui
                .selectable_label(current == key, label)
                .on_hover_cursor(CursorIcon::PointingHand);
            if response.has_focus() {
                focus_ring(ui, response.rect, 9);
            }
            if response.clicked() && current != key {
                picked = Some(key);
            }
        }
    });
    picked
}

fn plural(n: usize) -> &'static str {
    match n {
        0 => t("s", ""),
        1 => "",
        _ => "s",
    }
}
fn find_mut<'a>(lib: &'a mut Library, id: &str) -> Result<&'a mut Instance> {
    lib.instances
        .iter_mut()
        .find(|i| i.id == id)
        .context(t("Unknown instance", "Instance inconnue"))
}
fn profile_combo(ui: &mut Ui, profile: &mut String, names: &[String]) {
    ComboBox::from_id_salt("profile")
        .width(124.)
        .wrap_mode(TextWrapMode::Truncate)
        .selected_text(&*profile)
        .show_ui(ui, |ui| {
            for name in names {
                ui.selectable_value(profile, name.clone(), name);
            }
        });
}
fn accent(text: &str) -> [u8; 3] {
    let [_, r, g, b] = u32::from_str_radix(text.trim_start_matches('#'), 16)
        .unwrap_or(0x60ebb1)
        .to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first_setup_saves_the_chosen_language_even_when_skipped() {
        for profile in [None, Some(Preferences::default())] {
            let mut lib = Library::default();
            apply_setup(&mut lib, profile, false, true);
            let folder = tempfile::tempdir().unwrap();
            lib.save(folder.path()).unwrap();
            let saved = Library::open(folder.path()).unwrap();
            assert!(saved.welcome_done);
            assert_eq!(saved.preferences, profile);
            assert_eq!(saved.launcher_language, "fr");
            assert_eq!(saved.language, "fr");
        }
    }

    #[test]
    fn switching_launcher_language_keeps_the_existing_game_language() {
        let mut lib = Library::default();
        lib.language = "en".into();
        apply_setup(&mut lib, Some(Preferences::default()), false, false);
        assert_eq!(lib.launcher_language, "fr");
        assert_eq!(lib.language, "en");
        apply_setup(&mut lib, None, true, false);
        assert_eq!(lib.launcher_language, "en");
        assert_eq!(lib.preferences, Some(Preferences::default()));
    }

    #[test]
    fn simple_settings_switch_language_immediately_and_keep_the_game_preference() {
        let folder = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = Launcher::new(&ctx, folder.path().into(), Library::default());
        crate::i18n::set_english(true);
        let mut render = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 600.))),
                events,
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                SidePanel::left("test")
                    .exact_width(206.)
                    .frame(Frame::new().inner_margin(Margin::symmetric(16, 25)))
                    .show(ctx, |ui| app.sidebar(ui));
                CentralPanel::default()
                    .frame(Frame::new().inner_margin(26))
                    .show(ctx, |ui| app.settings(ui));
            })
            .shapes
            .into_iter()
            .filter_map(|s| {
                if let Shape::Text(text) = s.shape {
                    Some((
                        text.galley.text().to_owned(),
                        text.visual_bounding_rect().center(),
                    ))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
        };
        let labels = render(vec![]);
        assert!(labels.iter().any(|(s, _)| s == "Launcher language"));
        let pos = labels.iter().find(|(s, _)| s == "Français").unwrap().1;
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        render(vec![Event::PointerMoved(pos), click(true)]);
        let labels = render(vec![click(false)]);
        assert!(labels.iter().any(|(s, _)| s == "Langue du lanceur"));
        assert!(labels.iter().any(|(s, _)| s == "Comptes"));
        let saved = Library::open(folder.path()).unwrap();
        assert_eq!(saved.launcher_language, "fr");
        assert_eq!(saved.language, "en");
    }

    #[test]
    fn every_page_stays_reachable_in_the_smallest_window() {
        let folder = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = Launcher::new(&ctx, folder.path().into(), Library::default());
        app.library.advanced = true;
        for english in [true, false] {
            crate::i18n::set_english(english);
            let mut area = Rect::NOTHING;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 600.))),
                ..Default::default()
            };
            let shapes = ctx.run(input, |ctx| {
                SidePanel::left("test")
                    .exact_width(206.)
                    .frame(Frame::new().inner_margin(Margin::symmetric(16, 25)))
                    .show(ctx, |ui| {
                        app.sidebar(ui);
                        area = ui.max_rect();
                    });
            });
            let texts: Vec<_> = shapes
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        t.visual_bounding_rect(),
                        s.clip_rect,
                    )),
                    _ => None,
                })
                .collect();
            for (_, label) in app.pages() {
                assert!(texts.iter().any(|(s, ..)| s == label), "{label}");
            }
            for (n, (text, rect, clip)) in texts.iter().enumerate() {
                assert!(clip.expand(1.).contains_rect(*rect), "{text} is cut");
                assert!(area.expand(1.).contains_rect(*rect), "{text} overflows");
                for (other, r, _) in &texts[n + 1..] {
                    assert!(
                        !rect.shrink(1.).intersects(r.shrink(1.)),
                        "{text} / {other}"
                    );
                }
            }
        }
    }

    fn frame(app: &mut Launcher, ctx: &Context, events: Vec<Event>, close: bool) -> FullOutput {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(920., 600.))),
            events,
            ..Default::default()
        };
        if close {
            let view = input.viewports.entry(ViewportId::ROOT).or_default();
            view.events.push(ViewportEvent::Close);
        }
        ctx.run(input, |ctx| {
            eframe::App::update(app, ctx, &mut eframe::Frame::_new_kittest());
        })
    }

    fn texts(output: &FullOutput) -> Vec<(String, Rect, Rect)> {
        let text = |s: &epaint::ClippedShape| match &s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                t.visual_bounding_rect(),
                s.clip_rect,
            )),
            _ => None,
        };
        output.shapes.iter().filter_map(text).collect()
    }

    fn with_downloads(ctx: &Context, root: &std::path::Path) -> Launcher {
        let mut lib = Library::default();
        lib.welcome_done = true;
        lib.advanced = true;
        lib.instances.push(Instance::new(
            "one".into(),
            "One".into(),
            "1.26.51.1".into(),
            Kind::Gdk,
        ));
        let mut app = Launcher::new(ctx, root.into(), lib);
        app.downloads = downloads::filled(root);
        app.downloads.open(true);
        app
    }

    #[test]
    fn downloads_fit_the_smallest_window_in_both_languages() {
        let folder = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = with_downloads(&ctx, folder.path());
        app.name = "New".into();
        app.draft = Some(app.library.instances[0].clone());
        for english in [true, false] {
            crate::i18n::set_english(english);
            for (page, label) in [
                (
                    Page::Create,
                    t("Download and create", "Télécharger et créer l’instance"),
                ),
                (Page::Accounts, t("Sign in", "Se connecter")),
                (Page::Detail, t("Performance", "Performance")),
            ] {
                app.page = page;
                // The first frame only measures what goes in the scroll area.
                frame(&mut app, &ctx, vec![], false);
                let shown = texts(&frame(&mut app, &ctx, vec![], false));
                assert!(shown.iter().any(|(s, ..)| s == label), "{label}");
                for (n, (text, rect, clip)) in shown.iter().enumerate() {
                    if !clip.intersects(*rect) {
                        continue;
                    }
                    let inside =
                        rect.left() >= clip.left() - 1. && rect.right() <= clip.right() + 1.;
                    assert!(inside, "{text} is cut");
                    for (other, r, c) in &shown[n + 1..] {
                        let apart = !rect.shrink(1.).intersects(r.shrink(1.).intersect(*c));
                        assert!(apart, "{text} / {other}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_download_can_be_stopped_and_closing_waits_for_it() {
        crate::i18n::set_english(true);
        let folder = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut app = with_downloads(&ctx, folder.path());
        let cancel = Arc::new(AtomicBool::new(false));
        let start = |app: &mut Launcher| {
            let (tx, rx) = mpsc::channel();
            cancel.store(false, Ordering::Relaxed);
            app.task = Some(rx);
            app.cancel = Some(cancel.clone());
            tx.send(Update::Share("Downloading".into(), Some(0.5)))
                .unwrap();
            tx
        };
        let finish = |app: &Launcher| {
            let text = Ok("Stopped.".to_owned());
            Update::Done(Box::new(app.library.clone()), text, false)
        };
        let closes = |output: &FullOutput| {
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .contains(&ViewportCommand::Close)
        };

        let tx = start(&mut app);
        frame(&mut app, &ctx, vec![], false);
        let shown = texts(&frame(&mut app, &ctx, vec![], false));
        assert_eq!(app.progress, Some(0.5));
        let pos = shown
            .iter()
            .find(|(s, ..)| s == "Cancel")
            .unwrap()
            .1
            .center();
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerMoved(pos), click(true)],
            false,
        );
        frame(&mut app, &ctx, vec![click(false)], false);
        assert!(cancel.load(Ordering::Relaxed));
        // A late report does not hide that the player stopped it.
        tx.send(Update::Share("Downloading".into(), Some(0.6)))
            .unwrap();
        frame(&mut app, &ctx, vec![], false);
        assert_eq!(app.status, "Stopping…");
        tx.send(finish(&app)).unwrap();
        assert!(!closes(&frame(&mut app, &ctx, vec![], false)));
        assert!(app.task.is_none() && app.progress.is_none());

        let tx = start(&mut app);
        assert!(!closes(&frame(&mut app, &ctx, vec![], true)));
        assert!(cancel.load(Ordering::Relaxed));
        tx.send(finish(&app)).unwrap();
        assert!(closes(&frame(&mut app, &ctx, vec![], false)));

        // Copying files into an instance has to reach its end.
        let tx = start(&mut app);
        tx.send(Update::Progress("Copying".into())).unwrap();
        frame(&mut app, &ctx, vec![], true);
        assert!(!cancel.load(Ordering::Relaxed) && app.cancel.is_none());
        tx.send(finish(&app)).unwrap();
        assert!(!closes(&frame(&mut app, &ctx, vec![], false)));
    }

    #[test]
    fn play_time_retains_fractional_ticks_and_pending_jobs() {
        let mut lib = Library::default();
        lib.instances.push(Instance::new(
            "one".into(),
            "One".into(),
            "1".into(),
            Kind::Gdk,
        ));
        let id = lib.add_account("Account").unwrap();
        lib.bind("one", &id).unwrap();
        let active = BTreeMap::from([("one".to_owned(), 178)]);
        let mut clock = SessionClock::default();
        let mut days = 0;
        for tick in 0..20 {
            clock.advance(&active, Duration::from_millis(1500));
            if tick >= 3 {
                days += clock.flush(&mut lib).iter().map(|(_, n)| n).sum::<u64>();
            }
        }
        assert_eq!(days, 30);
        assert_eq!(lib.instances[0].total_play_seconds, 30);
        assert_eq!(lib.accounts[0].total_play_seconds, 30);
    }
}
