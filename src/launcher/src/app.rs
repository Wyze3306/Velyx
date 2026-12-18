use crate::{
    editor::{self, Editor},
    engine::{self, Job, Update},
    files::{self, Source},
    model::{Account, Instance, Kind, Library},
    options::{self, Preset},
    platform,
    style::*,
};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

#[derive(PartialEq, Clone, Copy)]
enum Page {
    Home,
    Accounts,
    Modules,
    Settings,
    Create,
    Detail,
}
const PAGES: [(Page, &str); 4] = [
    (Page::Home, "Instances"),
    (Page::Accounts, "Comptes"),
    (Page::Modules, "Modules"),
    (Page::Settings, "Paramètres"),
];

pub struct Launcher {
    root: PathBuf,
    library: Library,
    page: Page,
    mark: TextureHandle,
    task: Option<Receiver<Update>>,
    status: String,
    error: bool,
    sources: Vec<Source>,
    source: usize,
    manual: String,
    name: String,
    account: String,
    user: String,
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
}

impl Launcher {
    pub fn new(ctx: &Context, root: PathBuf, library: Library) -> Self {
        configure(ctx);
        let mut app = Self {
            root,
            library,
            page: Page::Home,
            mark: texture(ctx),
            task: None,
            status: String::new(),
            error: false,
            sources: vec![],
            source: 0,
            manual: String::new(),
            name: String::new(),
            account: String::new(),
            user: String::new(),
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
        self.set_status(Ok(match job {
            Job::Launch(_) => "Démarrage…",
            Job::Discover => "Recherche des versions…",
            Job::Install { .. } => "Préparation des fichiers…",
        }
        .into()));
        let root = self.root.clone();
        let library = self.library.clone();
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        std::thread::spawn(move || engine::run(root, library, job, tx));
    }

    fn receive(&mut self) {
        while let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok(Update::Progress(text)) => self.status = text,
                Ok(Update::Sources(list)) => {
                    self.sources = list;
                    self.source = 0;
                }
                Ok(Update::Done(library, result, installed)) => {
                    self.library = *library;
                    self.task = None;
                    if result.is_ok() && !matches!(self.page, Page::Create | Page::Detail) {
                        self.selected.clear();
                    }
                    if result.is_ok() && installed {
                        self.page = Page::Home;
                        self.name.clear();
                        self.account.clear();
                    }
                    self.set_status(result);
                    self.scan();
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.task = None;
                    self.set_status(Err(anyhow::anyhow!(
                        "Tâche interrompue. Vérifie la bibliothèque avant de réessayer."
                    )));
                }
            }
        }
    }

    fn scan(&mut self) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_scan);
        self.last_scan = now;
        let processes = match platform::processes() {
            Ok(p) => p,
            Err(e) => {
                self.set_status(Err(e));
                return;
            }
        };
        let mut active = BTreeMap::new();
        for i in &self.library.instances {
            if let Some(pid) = platform::pid(&self.root, i, &processes) {
                active.insert(i.id.clone(), pid);
            }
        }
        self.clock.advance(&self.active, elapsed);
        if self.task.is_none() {
            self.clock.flush(&mut self.library);
        }
        let stopped = self.active.keys().any(|id| !active.contains_key(id));
        self.active = active;
        if self.task.is_none()
            && (stopped || (!self.active.is_empty() && self.last_save.elapsed().as_secs() >= 60))
        {
            self.last_save = now;
            if let Err(e) = self.library.save(&self.root) {
                self.set_status(Err(e));
            }
        }
        let hold = self.library.high_power && !self.active.is_empty();
        if self.power != hold {
            if crate::tuning::power(hold) {
                self.power = hold;
            } else if hold {
                self.library.high_power = false;
                self.set_status(Err(anyhow::anyhow!(
                    "Mode haute performance indisponible sur cet ordinateur."
                )));
            }
        }
    }

    fn protect_changes(&mut self) -> bool {
        if self.editor.as_ref().is_some_and(Editor::dirty) {
            self.error = true;
            self.status = "Enregistre tes modifications ou clique sur « Annuler les changements » avant de continuer.".into();
            return true;
        }
        false
    }

    fn navigate(&mut self, page: Page) {
        if self.protect_changes() {
            return;
        }
        self.editor = None;
        self.page = page;
        self.confirm = None;
        self.status.clear();
        self.error = false;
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
        if matches!(page, Page::Create | Page::Detail) && self.sources.is_empty() {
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
        let names = editor::profiles(&self.root, i);
        let name = if names.iter().any(|n| n == profile) {
            profile
        } else {
            "Global"
        };
        match Editor::open(&self.root, i, name) {
            Ok(e) => self.editor = Some(e),
            Err(e) => self.set_status(Err(e)),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            icon(ui, self.mark.id());
            ui.label(RichText::new("Velyx").size(27.).strong());
        });
        ui.add_space(35.);
        for (index, (page, label)) in PAGES.iter().enumerate() {
            let active = self.page == *page
                || *page == Page::Home && matches!(self.page, Page::Create | Page::Detail);
            if nav(ui, index, label, active).clicked() {
                self.navigate(*page);
            }
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(
                dim(format!("Velyx    /    v{}", env!("CARGO_PKG_VERSION")))
                    .small()
                    .monospace(),
            );
            ui.separator();
            ui.horizontal(|ui| {
                let color = if self.active.is_empty() { MUTED } else { MINT };
                status_dot(ui, color);
                ui.label(match self.active.len() {
                    0 => "Jeu fermé".into(),
                    1 => "1 jeu ouvert".into(),
                    n => format!("{n} jeux ouverts"),
                });
            });
        });
    }

    fn home(&mut self, ui: &mut Ui) {
        let count = self
            .library
            .instances
            .iter()
            .filter(|i| !i.archived)
            .count();
        let accounts = self.library.accounts.len();
        let subtitle = format!(
            "{count} instance{}    /    {accounts} compte{}    /    {} en jeu",
            plural(count),
            plural(accounts),
            self.active.len()
        );
        horizon(ui, "Mes instances", &subtitle);
        ui.add_space(10.);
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
                ui.heading("Prépare ta première partie");
                ui.label(dim(
                    "Choisis une installation Bedrock, puis donne un nom à ton instance.",
                ));
                ui.label(dim(
                    "Tu pourras associer un compte et ajuster les modules avant de jouer.",
                ));
                ui.add_space(14.);
                if primary(ui, "+   Créer une instance").clicked() {
                    self.navigate(Page::Create);
                }
            });
            return;
        }
        ui.horizontal(|ui| {
            if !self.archive {
                let mut all =
                    !ready.is_empty() && ready.iter().all(|id| self.selected.contains(id));
                if ui
                    .add_enabled(
                        !ready.is_empty(),
                        Checkbox::new(&mut all, "Tout sélectionner"),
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
                if !targets.is_empty()
                    && ui
                        .button(format!("Lancer la sélection ({})", targets.len()))
                        .clicked()
                {
                    self.job(Job::Launch(targets));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if primary(ui, "+   Nouvelle instance").clicked() {
                    self.navigate(Page::Create);
                }
                if has_archived
                    && ui
                        .button(if self.archive { "Retour" } else { "Archives" })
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
                    .map(|a| a.label.clone())
                    .unwrap_or_else(|| "Sans compte".into());
                ui.push_id(&i.id, |ui| {
                    card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let mut checked = self.selected.contains(&i.id);
                            if !i.archived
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
                                    let label = format!(
                                        "{}   ·   {}   ·   {}",
                                        alias,
                                        if i.inject_velyx {
                                            &i.profile
                                        } else {
                                            "Vanilla"
                                        },
                                        i.game_version
                                    );
                                    ui.add(Label::new(dim(&label).size(13.)).truncate())
                                        .on_hover_text(label);
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if i.archived {
                                    if ui.button("Restaurer").clicked() {
                                        self.commit(
                                            |lib| {
                                                find_mut(lib, &i.id)?.archived = false;
                                                Ok(())
                                            },
                                            "Instance restaurée.",
                                        );
                                    }
                                    return;
                                }
                                if let Some(pid) = running {
                                    ui.label(
                                        RichText::new(format!("●   PID {pid}"))
                                            .color(MINT)
                                            .monospace(),
                                    );
                                } else if primary(ui, "▶   Jouer").clicked() {
                                    self.job(Job::Launch(vec![i.id.clone()]));
                                }
                                if ui.button("Gérer").clicked() {
                                    self.account = self
                                        .library
                                        .account(&i.id)
                                        .map(|a| a.id.clone())
                                        .unwrap_or_default();
                                    self.current = i.id.clone();
                                    self.draft = Some(i.clone());
                                    self.navigate(Page::Detail);
                                }
                                ui.label(dim(i.kind.label()).monospace().small());
                            });
                        });
                    });
                });
            }
        });
    }

    fn choose_source(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading("Installation Bedrock");
            if ui.button("Actualiser").clicked() {
                self.job(Job::Discover);
            }
        });
        if !self.sources.is_empty() {
            let label = |s: &Source| {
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
        ui.horizontal(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.manual)
                    .desired_width((ui.available_width() - 190.).max(96.))
                    .hint_text(r"C:\XboxGames\Minecraft for Windows\Content"),
            );
            if ui.button("Utiliser ce dossier").clicked() {
                let path = PathBuf::from(self.manual.trim().trim_matches('"'));
                let result = (|| {
                    ensure!(path.is_absolute(), "Saisis le chemin complet du dossier.");
                    let source = files::inspect(&path)?;
                    self.source = self.sources.len();
                    self.sources.push(source);
                    self.manual.clear();
                    Ok("Version locale détectée.".into())
                })();
                self.set_status(result);
            }
        });
        if let Some(s) = self.sources.get(self.source) {
            match s.kind {
                Kind::Gdk => {
                    ui.label(dim("GDK utilise le lancement direct. Les comptes Xbox et les mondes peuvent être partagés sous le même utilisateur Windows."));
                }
                Kind::Uwp => {
                    ui.label(dim("Ce paquet UWP reçoit une identité Windows dédiée. Active le mode développeur pour l’enregistrer."));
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
            .unwrap_or("Sans compte");
        ComboBox::from_id_salt("bind")
            .width(210.)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.account, String::new(), "Sans compte");
                for a in &self.library.accounts {
                    if a.instance_id.is_empty() || a.instance_id == id {
                        ui.selectable_value(&mut self.account, a.id.clone(), &a.label);
                    }
                }
            });
    }

    fn create(&mut self, ui: &mut Ui) {
        if ui.button("‹   Mes instances").clicked() {
            self.navigate(Page::Home);
        }
        ui.heading("Nouvelle instance");
        ScrollArea::vertical().show(ui, |ui| {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label("Nom de l’instance");
                ui.add(
                    TextEdit::singleline(&mut self.name)
                        .char_limit(64)
                        .hint_text("Par exemple, Survie entre amis"),
                );
                ui.label("Compte associé");
                self.account_combo(ui, "");
                ui.label(dim(
                    "Crée tes libellés dans Comptes. La connexion Microsoft se fait dans le jeu.",
                ));
                ui.separator();
                self.choose_source(ui);
                ui.separator();
                let can = !self.name.trim().is_empty() && self.source < self.sources.len();
                ui.add_enabled_ui(can, |ui| {
                    if primary(ui, "Créer l’instance").clicked() {
                        self.job(Job::Install {
                            source: self.sources[self.source].clone(),
                            name: self.name.clone(),
                            replace: None,
                            account: self.account.clone(),
                        });
                    }
                });
            });
        });
    }

    fn detail(&mut self, ui: &mut Ui) {
        let Some(mut item) = self.draft.take() else {
            return;
        };
        if ui.button("‹   Mes instances").clicked() {
            self.navigate(Page::Home);
        }
        let busy = self.active.contains_key(&item.id);
        if busy {
            ui.colored_label(AMBER, "Ferme cette instance pour modifier ses réglages.");
        }
        ui.add_enabled_ui(!busy, |ui| {
            ScrollArea::vertical().id_salt("detail").show(ui, |ui| {
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        block(ui, &item.id);
                        ui.vertical(|ui| {
                            ui.heading(&item.name);
                            ui.label(dim(format!("{}   ·   {}   ·   {} min enregistrées", item.kind.label(), item.game_version, item.total_play_seconds / 60)));
                        });
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Nom");
                        ui.add(TextEdit::singleline(&mut item.name).char_limit(64).desired_width(200.));
                        ui.label("Compte");
                        self.account_combo(ui, &item.id);
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut item.inject_velyx, "Charger Velyx en jeu");
                        ui.label("Profil au lancement");
                        let names = editor::profiles(&self.root, &item);
                        profile_combo(ui, &mut item.profile, names);
                    });
                    if item.kind == Kind::Gdk {
                        ui.label(dim("Les données Xbox et Bedrock peuvent être communes aux instances GDK. Utilise Comptes pour ouvrir une session Windows distincte."));
                    }
                    ui.horizontal(|ui| {
                        let save = primary(ui, "Enregistrer").clicked();
                        let edit = ui.button("Enregistrer et modifier les modules").clicked();
                        if save || edit {
                            let account = self.account.clone();
                            item.name = item.name.trim().to_owned();
                            if self.commit(
                                |lib| {
                                    ensure!(!item.name.is_empty(), "Nom manquant");
                                    ensure!(!lib.instances.iter().any(|i| i.id != item.id && i.name.to_lowercase() == item.name.to_lowercase()), "Nom déjà utilisé");
                                    let target = find_mut(lib, &item.id)?;
                                    target.profile.clone_from(&item.profile);
                                    target.name.clone_from(&item.name);
                                    target.inject_velyx = item.inject_velyx;
                                    lib.bind(&item.id, &account)
                                },
                                "Instance enregistrée.",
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
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.heading("Graphismes");
                    ui.label(dim(if item.kind == Kind::Gdk { "Les préréglages GDK s’appliquent aux données partagées de cet utilisateur Windows." } else { "La première modification conserve une copie du fichier options.txt de cette instance." }));
                    ui.horizontal_wrapped(|ui| {
                        for (name, preset) in [("Performance", Preset::Fast), ("Équilibré", Preset::Balanced), ("Restaurer l’original", Preset::Restore)] {
                            if ui.button(name).clicked() {
                                self.set_status(options::apply(&self.root, &item, preset).map(|_| "Options graphiques enregistrées.".into()));
                            }
                        }
                    });
                    let key = if item.kind == Kind::Uwp { format!("{}!{}", item.package_family_name, item.application_id) } else { item.dir(&self.root).join(files::GAME).to_string_lossy().to_string() };
                    self.tuning(ui, &key, "Utiliser le GPU haute performance");
                });
                card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.choose_source(ui);
                    let source = self.sources.get(self.source).cloned();
                    if ui.add_enabled(source.as_ref().is_some_and(|s| s.kind == item.kind), Button::new("Changer de version")).clicked() {
                        self.confirm = Some("replace".into());
                    }
                    if self.confirm.as_deref() == Some("replace")
                        && let Some(source) = source
                    {
                        ui.colored_label(AMBER, "Les fichiers du jeu seront remplacés. Sauvegarde tes mondes avant un changement de version.");
                        if ui.button("Confirmer le remplacement").clicked() {
                            self.job(Job::Install {
                                source,
                                name: item.name.clone(),
                                replace: Some(item.id.clone()),
                                account: String::new(),
                            });
                            self.confirm = None;
                        }
                    }
                });
                ui.label(dim(item.dir(&self.root).display().to_string()).small());
                let profile_path = item.client(&self.root);
                ui.label(dim(format!("Profils et journaux  ·  {}", profile_path.display())).small());
                if profile_path.is_dir() && ui.button("Ouvrir les fichiers du client").clicked() {
                    self.set_status(std::process::Command::new("explorer.exe").arg(profile_path).spawn().map(|_| "Dossier ouvert.".into()).map_err(Into::into));
                }
                if ui.button("Archiver sans supprimer les fichiers").clicked()
                    && self.commit(
                        |lib| {
                            find_mut(lib, &item.id)?.archived = true;
                            lib.bind(&item.id, "")
                        },
                        "Instance archivée. Les fichiers sont conservés.",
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
        ui.heading("Comptes");
        ui.label(dim("Associe un libellé à chaque instance. Connecte-toi dans Minecraft avec le compte Xbox correspondant."));
        ScrollArea::vertical().id_salt("accounts").show(ui, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.add(TextEdit::singleline(&mut self.alias).char_limit(48).hint_text("Nom du compte"));
                if primary(ui, "+   Ajouter").clicked() || (resp.lost_focus() && ui.input(|k| k.key_pressed(Key::Enter))) {
                    let name = self.alias.clone();
                    if self.commit(|lib| lib.add_account(&name).map(|_| ()), "Compte ajouté. Choisis Modifier pour lui associer une instance.") {
                        self.alias.clear();
                    }
                }
            });
            for a in self.library.accounts.clone() {
                ui.push_id(&a.id, |ui| {
                    card().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let label = |lib: &Library, id: &str| lib.instances.iter().find(|i| i.id == id).map(|i| i.name.clone()).unwrap_or("Aucune instance".into());
                        let mut edit = self.edit_account.clone().filter(|v| v.id == a.id);
                        if let Some(ref mut data) = edit {
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Nom");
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
                                    ui.selectable_value(&mut data.instance_id, String::new(), "Aucune instance");
                                    for i in self.library.instances.iter().filter(|i| !i.archived) {
                                        if self.library.account(&i.id).is_none_or(|b| b.id == a.id) {
                                            ui.selectable_value(&mut data.instance_id, i.id.clone(), &i.name);
                                        }
                                    }
                                });
                                ui.add(TextEdit::singleline(&mut data.note).hint_text("Note facultative"));
                            });
                            self.edit_account = Some(data.clone());
                            ui.horizontal(|ui| {
                                if primary(ui, "Enregistrer").clicked() {
                                    data.label = data.label.trim().into();
                                    if self.commit(
                                        |lib| {
                                            ensure!(!data.label.is_empty() && !lib.accounts.iter().any(|b| b.id != a.id && b.label.to_lowercase() == data.label.to_lowercase()), "Nom vide ou déjà utilisé");
                                            let target = lib.accounts.iter_mut().find(|b| b.id == a.id).context("Compte inconnu")?;
                                            data.last_used_ms = target.last_used_ms;
                                            data.total_play_seconds = target.total_play_seconds;
                                            *target = data.clone();
                                            if !data.instance_id.is_empty() {
                                                lib.bind(&data.instance_id, &a.id)?;
                                            }
                                            Ok(())
                                        },
                                        "Compte enregistré.",
                                    ) {
                                        self.edit_account = None;
                                    }
                                }
                                if ui.button("Annuler").clicked() {
                                    self.edit_account = None;
                                }
                                if ui.button(if self.confirm.as_ref() == Some(&a.id) { "Confirmer la suppression du libellé" } else { "Supprimer" }).clicked() {
                                    if self.confirm.as_ref() == Some(&a.id) {
                                        self.commit(
                                            |lib| {
                                                lib.accounts.retain(|v| v.id != a.id);
                                                Ok(())
                                            },
                                            "Libellé supprimé. La connexion Xbox reste en place.",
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
                                let info = format!("{}   ·   {} min enregistrées", label(&self.library, &a.instance_id), a.total_play_seconds / 60);
                                ui.allocate_ui_with_layout(vec2(ui.available_width() - 230., 48.), Layout::top_down(Align::Min), |ui| {
                                    ui.add(Label::new(RichText::new(&title).strong()).truncate()).on_hover_text(title);
                                    ui.add(Label::new(dim(&info)).truncate()).on_hover_text(info);
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.button("Modifier").clicked() {
                                        self.edit_account = Some(a.clone());
                                        self.confirm = None;
                                    }
                                    if !a.instance_id.is_empty() && !self.active.contains_key(&a.instance_id) && ui.button("Jouer").clicked() {
                                        self.job(Job::Launch(vec![a.instance_id.clone()]));
                                    }
                                });
                            });
                        }
                    });
                });
            }
            ui.add_space(8.);
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Séparer les sessions Xbox");
                ui.label(dim("Avec GDK, deux jeux peuvent partager les données du même utilisateur Windows. Pour un autre compte, ouvre Velyx sous un autre utilisateur Windows existant. Celui-ci doit pouvoir lire Velyx.exe et posséder l’accès au jeu."));
                ui.label(dim("Windows demande son mot de passe dans une fenêtre système. Velyx ne le reçoit jamais."));
                ui.horizontal(|ui| {
                    ui.add(TextEdit::singleline(&mut self.user).hint_text(r"PC\utilisateur"));
                    if ui.button("Ouvrir une autre session").clicked() {
                        self.set_status(platform::other_user(&self.user).map(|_| "Suis les indications de Windows dans la nouvelle fenêtre.".into()));
                    }
                });
            });
        });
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
            ui.label("Crée d’abord une instance pour lui attribuer un profil.");
            if primary(ui, "Créer une instance").clicked() {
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
            profile_combo(ui, &mut profile, editor::profiles(&self.root, &i));
            if let Some(editor) = self.editor.as_mut().filter(|e| e.dirty()) {
                if ui.button("Annuler les changements").clicked() {
                    editor.discard();
                    self.status.clear();
                }
            } else if ui.button("Recharger").clicked() {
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
            ui.label(
                "Instance ouverte. Utilise Inser dans le jeu ou ferme-le pour modifier ce profil.",
            );
            return;
        }
        if !i.inject_velyx {
            ui.colored_label(
                AMBER,
                "Le chargement du client est désactivé dans les réglages de cette instance.",
            );
        }
        let key = i
            .game_version
            .split('.')
            .take(2)
            .collect::<Vec<_>>()
            .join(".");
        let has_compat = matches!(
            i.game_version.as_str(),
            "1.26.44.3" | "1.26.45.1" | "1.26.50.27" | "1.26.51.1"
        ) && (option_env!("VELYX_COMPAT").is_some_and(|p| !p.is_empty())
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
            ui.label(dim(format!(
                "Pack {key} absent. Les modules qui lisent le jeu auront des fonctions limitées."
            )));
        }
        if let Some(editor) = &mut self.editor
            && let Some(result) = editor.show(ui, &self.root, &i)
        {
            self.set_status(result);
        }
    }

    fn tuning(&mut self, ui: &mut Ui, key: &str, label: &str) {
        if let Ok(mut state) = crate::tuning::tuning(key, None)
            && ui.checkbox(&mut state, label).changed()
        {
            self.set_status(
                crate::tuning::tuning(key, Some(state)).map(|_| "Réglage Windows modifié.".into()),
            );
        }
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.heading("Paramètres");
        ScrollArea::vertical().id_salt("settings-main").show(ui, |ui| {
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Lancement");
                let mut timeout = self.library.launch_timeout;
                if ui.add(Slider::new(&mut timeout, 10..=120).suffix(" s").text("Délai avant de signaler un échec")).changed() {
                    self.commit(
                        |l| {
                            l.launch_timeout = timeout;
                            Ok(())
                        },
                        "Délai enregistré.",
                    );
                }
                let mut copy = self.library.copy_files;
                if ui.checkbox(&mut copy, "Copier tous les fichiers pour les nouvelles installations").changed() {
                    self.commit(
                        |l| {
                            l.copy_files = copy;
                            Ok(())
                        },
                        "Mode de copie enregistré.",
                    );
                }
                ui.label(dim("Sinon, Velyx utilise des liens physiques pour les ressources compatibles et copie les fichiers de configuration et les exécutables."));
                let mut power = self.library.high_power;
                if ui.checkbox(&mut power, "Mode haute performance pendant le jeu").changed() {
                    self.commit(
                        |l| {
                            l.high_power = power;
                            Ok(())
                        },
                        "Préférence d’alimentation enregistrée.",
                    );
                }
                self.tuning(ui, "", "Enregistrement Xbox Game Bar en arrière-plan");
            });
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading("Client en jeu");
                ui.horizontal(|ui| {
                    ui.label("Langue des nouveaux profils");
                    for (key, label) in [("fr", "Français"), ("en", "English")] {
                        if ui.selectable_label(self.library.language == key, label).clicked() {
                            self.commit(
                                |l| {
                                    l.language = key.into();
                                    Ok(())
                                },
                                "Langue par défaut enregistrée.",
                            );
                        }
                    }
                });
                ui.label(dim("Inser ouvre le menu. Ctrl + K lance la recherche et F6 ouvre l’éditeur du HUD. Ces raccourcis sont modifiables dans le jeu."));
                ui.separator();
                ui.label("Dossier Velyx");
                ui.label(RichText::new(self.root.display().to_string()).monospace().small());
                ui.label(dim("Les signatures de version se placent dans assets/signatures. Le dossier des profils et journaux est indiqué dans Gérer pour chaque instance."));
                if ui.button("Ouvrir le dossier").clicked() {
                    self.set_status(std::process::Command::new("explorer.exe").arg(&self.root).spawn().map(|_| "Dossier ouvert.".into()).map_err(Into::into));
                }
            });
        });
    }
}

impl eframe::App for Launcher {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.receive();
        if self.last_scan.elapsed() >= Duration::from_secs(1) {
            self.scan();
        }
        let busy = self.task.is_some();
        if ctx.input(|i| i.viewport().close_requested()) && (busy || self.protect_changes()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        ctx.request_repaint_after(Duration::from_millis(if busy { 100 } else { 1000 }));
        SidePanel::left("sidebar")
            .exact_width(197.)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(PANEL)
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
                        .fill(PANEL)
                        .inner_margin(Margin::symmetric(19, 12)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if busy {
                            ui.spinner();
                        } else if ui.small_button("×").clicked() {
                            self.status.clear();
                        }
                        ScrollArea::vertical().max_height(90.).show(ui, |ui| {
                            ui.colored_label(
                                if self.error {
                                    AMBER
                                } else if busy {
                                    TEXT
                                } else {
                                    MINT
                                },
                                &self.status,
                            );
                        });
                    });
                });
        }
        CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(26))
            .show(ctx, |ui| {
                if busy {
                    ui.disable();
                }
                match self.page {
                    Page::Home => self.home(ui),
                    Page::Accounts => self.accounts(ui),
                    Page::Modules => self.modules(ui),
                    Page::Settings => self.settings(ui),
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

    fn flush(&mut self, lib: &mut Library) {
        for (id, elapsed) in &mut self.0 {
            let seconds = elapsed.as_secs();
            if seconds == 0 {
                continue;
            }
            *elapsed -= Duration::from_secs(seconds);
            if let Some(i) = lib.instances.iter_mut().find(|i| i.id == *id) {
                i.total_play_seconds = i.total_play_seconds.saturating_add(seconds);
            }
            if let Some(a) = lib.accounts.iter_mut().find(|a| a.instance_id == *id) {
                a.total_play_seconds = a.total_play_seconds.saturating_add(seconds);
            }
        }
    }
}

fn plural(n: usize) -> &'static str {
    if n > 1 { "s" } else { "" }
}
fn find_mut<'a>(lib: &'a mut Library, id: &str) -> Result<&'a mut Instance> {
    lib.instances
        .iter_mut()
        .find(|i| i.id == id)
        .context("Instance inconnue")
}
fn profile_combo(ui: &mut Ui, profile: &mut String, names: Vec<String>) {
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
        for tick in 0..20 {
            clock.advance(&active, Duration::from_millis(1500));
            if tick >= 3 {
                clock.flush(&mut lib);
            }
        }
        assert_eq!(lib.instances[0].total_play_seconds, 30);
        assert_eq!(lib.accounts[0].total_play_seconds, 30);
    }
}
