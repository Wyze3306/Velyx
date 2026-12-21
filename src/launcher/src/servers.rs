//! Favourite servers, their live status and one-click joining.
//!
//! Joining uses the game's own link, `minecraft://connect/`. Opening it through
//! Windows reaches whichever Minecraft is registered on this computer, which is
//! never a Velyx copy. A GDK game reads the link from its command line when it
//! starts, so Velyx offers this only for an instance it is about to start.
//! Everywhere else the page offers the address instead of guessing.
use crate::i18n::t;
use crate::model::{Instance, Kind, Library, now};
use crate::ping::{self, Info, Outcome};
use crate::store::Document;
use crate::style::*;
use crate::when;
use anyhow::{Context as _, Result, bail, ensure};
use eframe::egui::{self, *};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 19132;
const REFRESH: Duration = Duration::from_secs(30);
const WORKERS: usize = 6;
const LIMIT: usize = 200;

/// Addresses published by the servers themselves. They are only contacted
/// once the player has added them.
const SUGGESTIONS: [(&str, &str); 2] = [
    ("The Hive", "nethernet.playhive.com"),
    ("CubeCraft", "play.cubecraft.net"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

impl Server {
    pub fn address(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == DEFAULT_PORT {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// The link documented by Microsoft for joining an external server.
    pub fn link(&self) -> Result<String> {
        let (host, port) = parse(&self.host, Some(self.port))?;
        Ok(format!(
            "minecraft://connect/?serverUrl={}&serverPort={port}",
            encode(&host)
        ))
    }
}

/// Percent-encode everything outside the characters no parser gives a meaning.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Accept `host`, `host:port` or `[ipv6]:port`. A port typed in the address
/// wins over the separate field.
pub fn parse(address: &str, port: Option<u16>) -> Result<(String, u16)> {
    let invalid = || {
        t(
            "This address isn’t valid. Enter a name such as play.example.net or an IP address.",
            "Cette adresse n’est pas valide. Saisis un nom comme play.exemple.net ou une adresse IP.",
        )
    };
    let text = address.trim();
    ensure!(!text.contains('/'), invalid());
    let (host, typed) = if let Some(rest) = text.strip_prefix('[') {
        let (host, rest) = rest.split_once(']').context(invalid())?;
        ensure!(host.parse::<Ipv6Addr>().is_ok(), invalid());
        match rest {
            "" => (host, None),
            _ => (host, Some(rest.strip_prefix(':').context(invalid())?)),
        }
    } else if text.parse::<Ipv6Addr>().is_ok() {
        (text, None)
    } else {
        match text.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (text, None),
        }
    };
    let port = match typed {
        Some(p) => Some(number(p)?),
        None => port,
    }
    .unwrap_or(DEFAULT_PORT);
    ensure!(port != 0, bad_port());
    let host = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    if host.parse::<Ipv6Addr>().is_ok() || host.parse::<Ipv4Addr>().is_ok() {
        return Ok((host, port));
    }
    let labels: Vec<_> = host.split('.').collect();
    ensure!(
        host.len() <= 253
            && labels.iter().all(|l| {
                (1..=63).contains(&l.len())
                    && l.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                    && !l.starts_with('-')
                    && !l.ends_with('-')
            })
            // An incomplete IP address is not a name.
            && !labels
                .last()
                .is_some_and(|l| l.bytes().all(|b| b.is_ascii_digit())),
        invalid()
    );
    Ok((host, port))
}

fn bad_port() -> &'static str {
    t(
        "The port is a number between 1 and 65535. Most servers use 19132.",
        "Le port est un nombre entre 1 et 65535. La plupart des serveurs utilisent 19132.",
    )
}

fn number(text: &str) -> Result<u16> {
    let text = text.trim();
    ensure!(
        !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()),
        bad_port()
    );
    text.parse().ok().filter(|&n| n != 0).with_context(bad_port)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Book {
    /// Read one by one, so an unreadable row cannot hide the others.
    servers: Vec<serde_json::Value>,
    instance: String,
}

/// The validated rows, then the ones that stay in the file without ever
/// reaching the page or the network.
fn rows(book: &Book) -> (Vec<Server>, Vec<serde_json::Value>) {
    let mut list: Vec<Server> = Vec::new();
    let mut other = Vec::new();
    for row in &book.servers {
        let valid = serde_json::from_value::<Server>(row.clone())
            .ok()
            .and_then(|s| parse(&s.host, Some(s.port)).ok().map(|a| (s, a)));
        let Some((mut s, (host, port))) = valid else {
            other.push(row.clone());
            continue;
        };
        (s.host, s.port) = (host, port);
        s.name = title(&s.name, &s.host);
        if s.id.is_empty() || list.iter().any(|o| o.id == s.id) {
            s.id = free_id(&list);
        }
        if list.len() < LIMIT && !list.iter().any(|o| o.host == s.host && o.port == s.port) {
            list.push(s);
        }
    }
    (list, other)
}

fn title(name: &str, host: &str) -> String {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect::<String>()
        .trim()
        .into();
    if name.is_empty() { host.into() } else { name }
}

fn free_id(list: &[Server]) -> String {
    let time = now();
    (0..)
        .map(|n| format!("{time:x}-{n}"))
        .find(|id| !list.iter().any(|s| s.id == *id))
        .unwrap_or_default()
}

fn insert(
    list: &mut Vec<Server>,
    id: Option<&str>,
    name: &str,
    address: &str,
    port: &str,
) -> Result<()> {
    let port = if port.trim().is_empty() {
        None
    } else {
        Some(number(port)?)
    };
    let (host, port) = parse(address, port)?;
    ensure!(
        !list
            .iter()
            .any(|s| Some(s.id.as_str()) != id && s.host == host && s.port == port),
        t(
            "This server is already in your list.",
            "Ce serveur est déjà dans ta liste."
        )
    );
    let name = title(name, &host);
    match id {
        Some(id) => {
            let row = list
                .iter_mut()
                .find(|s| s.id == id)
                .context(t("Unknown server", "Serveur inconnu"))?;
            (row.name, row.host, row.port) = (name, host, port);
        }
        None => {
            ensure!(
                list.len() < LIMIT,
                t("Your list is full.", "Ta liste est pleine.")
            );
            list.push(Server {
                id: free_id(list),
                name,
                host,
                port,
            });
        }
    }
    Ok(())
}

/// Whether Play can really lead to this server with this instance.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Way {
    Ready,
    NoInstance,
    /// A running game no longer reads its command line.
    Running,
    /// The older package format has no dependable way to receive the link.
    Uwp,
    /// The link's form for a bare IPv6 address is not documented.
    Ipv6,
}

pub fn way(instance: Option<&Instance>, running: bool, server: &Server) -> Way {
    match instance {
        None => Way::NoInstance,
        Some(_) if running => Way::Running,
        Some(i) if i.kind != Kind::Gdk => Way::Uwp,
        Some(_) if server.host.contains(':') => Way::Ipv6,
        Some(_) => Way::Ready,
    }
}

pub enum Event {
    Join { instance: String, server: Server },
    Status(Result<String>),
    Create,
    Page,
}

#[derive(Default)]
struct Form {
    id: Option<String>,
    name: String,
    address: String,
    port: String,
    error: Option<String>,
    /// Put the cursor in the address on the next frame.
    focus: bool,
}

struct State {
    host: String,
    port: u16,
    outcome: Outcome,
}

type Answer = (String, State);

pub struct Servers {
    book: Document<Book>,
    list: Vec<Server>,
    unread: Vec<serde_json::Value>,
    states: BTreeMap<String, State>,
    task: Option<Receiver<Answer>>,
    refreshed: Option<Instant>,
    form: Option<Form>,
    confirm: Option<String>,
}

/// What the page needs to know about the player's games.
pub struct Games<'a> {
    pub library: &'a Library,
    pub active: &'a BTreeMap<String, u32>,
}

impl Games<'_> {
    /// The saved choice, then the last game played that can join a server.
    fn choice(&self, saved: &str) -> Option<&Instance> {
        let live = || self.library.instances.iter().filter(|i| !i.archived);
        live()
            .find(|i| i.id == saved)
            .or_else(|| {
                live()
                    .filter(|i| i.kind == Kind::Gdk)
                    .max_by_key(|i| i.last_played_ms)
            })
            .or_else(|| live().next())
    }

    fn way(&self, instance: Option<&Instance>, server: &Server) -> Way {
        let running = instance.is_some_and(|i| self.active.contains_key(&i.id));
        way(instance, running, server)
    }
}

impl Servers {
    pub fn new(root: &Path) -> Self {
        let book = Document::<Book>::open(root.join("servers.json"));
        let (list, unread) = rows(&book.data);
        Self {
            list,
            unread,
            book,
            states: BTreeMap::new(),
            task: None,
            refreshed: None,
            form: None,
            confirm: None,
        }
    }

    pub fn list(&self) -> &[Server] {
        &self.list
    }

    pub fn close_dialogs(&mut self) {
        self.form = None;
        self.confirm = None;
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Vec<Server>) -> Result<()>) -> Result<()> {
        let mut list = self.list.clone();
        edit(&mut list)?;
        let mut rows = list
            .iter()
            .map(serde_json::to_value)
            .collect::<Result<Vec<_>, _>>()?;
        rows.extend(self.unread.iter().cloned());
        self.book.commit(|b| {
            b.servers = rows;
            Ok(())
        })?;
        self.list = list;
        Ok(())
    }

    fn state(&self, server: &Server) -> Option<&Outcome> {
        self.states
            .get(&server.id)
            .filter(|s| s.host == server.host && s.port == server.port)
            .map(|s| &s.outcome)
    }

    /// Collect answers and ask again while the servers are on screen.
    /// `shown` counts the rows the player can see, zero on other pages.
    pub fn tick(&mut self, ctx: &Context, shown: usize) {
        while let Some(rx) = &self.task {
            match rx.try_recv() {
                Ok((id, state)) => {
                    self.states.insert(id, state);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.task = None,
            }
        }
        let shown = shown.min(self.list.len());
        if shown == 0 || self.task.is_some() {
            return;
        }
        let new: Vec<_> = self.list[..shown]
            .iter()
            .filter(|s| self.state(s).is_none())
            .cloned()
            .collect();
        if !new.is_empty() {
            self.ask(ctx, new);
            return;
        }
        // A game in front of the launcher keeps the connection to itself.
        if !ctx.input(|i| i.focused) {
            return;
        }
        let age = self.refreshed.map_or(REFRESH, |at| at.elapsed());
        if age >= REFRESH {
            self.ask(ctx, self.list[..shown].to_vec());
        } else {
            ctx.request_repaint_after(REFRESH - age);
        }
    }

    pub fn refresh(&mut self, ctx: &Context) {
        if self.task.is_none() && !self.list.is_empty() {
            self.ask(ctx, self.list.clone());
        }
    }

    fn ask(&mut self, ctx: &Context, servers: Vec<Server>) {
        self.refreshed = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        self.task = Some(rx);
        let workers = servers.len().min(WORKERS);
        let queue = Arc::new(Mutex::new(VecDeque::from(servers)));
        for _ in 0..workers {
            let (tx, queue, ctx) = (tx.clone(), queue.clone(), ctx.clone());
            std::thread::spawn(move || {
                loop {
                    let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                    let Some(s) = next else { break };
                    let outcome = ping::query(&s.host, s.port);
                    let state = State {
                        host: s.host,
                        port: s.port,
                        outcome,
                    };
                    if tx.send((s.id, state)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
                drop(tx);
                ctx.request_repaint();
            });
        }
    }

    pub fn show(&mut self, ui: &mut Ui, games: &Games) -> Option<Event> {
        let mut event = self
            .book
            .notice
            .take()
            .map(|n| Event::Status(Err(anyhow::anyhow!(n))));
        let chosen = games.choice(&self.book.data.instance).cloned();
        ui.horizontal(|ui| {
            ui.heading(t("Servers", "Serveurs"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.list.is_empty() {
                    return;
                }
                if primary(ui, t("+   Add a server", "+   Ajouter un serveur")).clicked() {
                    self.form = Some(Form {
                        focus: true,
                        ..Default::default()
                    });
                    self.confirm = None;
                }
                if self.task.is_some() {
                    ui.add_sized([31., 31.], Spinner::new().size(18.));
                } else if ui.button(t("Refresh", "Actualiser")).clicked() {
                    self.refresh(ui.ctx());
                }
            });
        });
        if self.list.is_empty() {
            ScrollArea::vertical()
                .id_salt("no-servers")
                .show(ui, |ui| self.empty(ui, &mut event));
            return event;
        }
        let several = games
            .library
            .instances
            .iter()
            .filter(|i| !i.archived)
            .count()
            > 1;
        if several && let Some(current) = &chosen {
            let mut id = current.id.clone();
            ui.horizontal(|ui| {
                ui.label(dim(ui, t("Play with", "Jouer avec")));
                ComboBox::from_id_salt("server-instance")
                    .width(200.)
                    .wrap_mode(TextWrapMode::Truncate)
                    .selected_text(&current.name)
                    .show_ui(ui, |ui| {
                        for i in games.library.instances.iter().filter(|i| !i.archived) {
                            ui.selectable_value(&mut id, i.id.clone(), &i.name);
                        }
                    });
            });
            if id != current.id
                && let Err(e) = self.book.commit(|b| {
                    b.instance = id;
                    Ok(())
                })
            {
                event = Some(Event::Status(Err(e)));
            }
        } else {
            ui.label(dim(
                ui,
                t(
                    "Your favourites, with live player counts.",
                    "Tes favoris, avec le nombre de joueurs en direct.",
                ),
            ));
        }
        // What prevents Play everywhere is said once, above the list.
        let blocked = self
            .list
            .iter()
            .map(|s| games.way(chosen.as_ref(), s))
            .find(|way| !matches!(way, Way::Ready | Way::Ipv6));
        if let Some(way) = blocked {
            ui.label(dim(ui, explain(way, chosen.as_ref())));
        }
        ui.add_space(2.);
        ScrollArea::vertical().id_salt("servers").show(ui, |ui| {
            if self.form.as_ref().is_some_and(|f| f.id.is_none()) {
                self.form(ui, &mut event);
            }
            let count = self.list.len();
            for (index, server) in self.list.clone().into_iter().enumerate() {
                ui.push_id(&server.id, |ui| {
                    if self.form.as_ref().is_some_and(|f| f.id.as_ref() == Some(&server.id)) {
                        self.form(ui, &mut event);
                    } else {
                        self.row(ui, games, chosen.as_ref(), &server, (index, count), &mut event);
                    }
                });
            }
            ui.add_space(2.);
            if blocked.is_none() {
                let text = t(
                    "Play starts your instance and asks Minecraft to join. If the game stays on its home screen, copy the address and add it in the Servers tab.",
                    "Jouer ouvre ton instance et demande à Minecraft de rejoindre le serveur. Si le jeu reste sur son accueil, copie l’adresse et ajoute-la dans l’onglet Serveurs.",
                );
                ui.label(dim(ui, text).small());
            }
            if chosen.is_none()
                && ui.button(t("Create an instance", "Créer une instance")).clicked()
            {
                event = Some(Event::Create);
            }
            ui.add_space(8.);
        });
        event
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        games: &Games,
        instance: Option<&Instance>,
        server: &Server,
        (index, count): (usize, usize),
        event: &mut Option<Event>,
    ) {
        let copy = |ui: &Ui| {
            ui.ctx().copy_text(server.address());
            Event::Status(Ok(crate::trf!(
                "Address copied   ·   {}",
                "Adresse copiée   ·   {}",
                server.address()
            )))
        };
        let state = self.state(server).cloned();
        let way = games.way(instance, server);
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                server_tile(ui, state.as_ref().map(|s| matches!(s, Outcome::Online(_))));
                ui.add_space(3.);
                let w = (ui.available_width() - 372.).max(120.);
                ui.allocate_ui_with_layout(vec2(w, 50.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(w);
                    ui.spacing_mut().item_spacing.y = 5.;
                    ui.add(Label::new(RichText::new(&server.name).strong().size(18.)).truncate())
                        .on_hover_text(&server.name);
                    self.detail(ui, server, state.as_ref());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.menu_button(RichText::new("•••").size(11.), |ui| {
                        ui.set_min_width(170.);
                        if way == Way::Ready
                            && ui.button(t("Copy address", "Copier l’adresse")).clicked()
                        {
                            *event = Some(copy(ui));
                            ui.close_menu();
                        }
                        if ui.button(t("Edit", "Modifier")).clicked() {
                            self.confirm = None;
                            self.form = Some(Form {
                                id: Some(server.id.clone()),
                                name: server.name.clone(),
                                address: server.host.clone(),
                                port: server.port.to_string(),
                                error: None,
                                focus: true,
                            });
                            ui.close_menu();
                        }
                        for (label, target) in [
                            (t("Move up", "Monter"), index.checked_sub(1)),
                            (
                                t("Move down", "Descendre"),
                                Some(index + 1).filter(|n| *n < count),
                            ),
                        ] {
                            if ui
                                .add_enabled(target.is_some(), Button::new(label))
                                .clicked()
                                && let Some(target) = target
                            {
                                if let Err(e) = self.edit(|list| {
                                    list.swap(index, target);
                                    Ok(())
                                }) {
                                    *event = Some(Event::Status(Err(e)));
                                }
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button(t("Remove…", "Supprimer…")).clicked() {
                            self.confirm = Some(server.id.clone());
                            self.form = None;
                            ui.close_menu();
                        }
                    })
                    .response
                    .on_hover_text(t("More options", "Plus d’options"));
                    let play = [104., 38.];
                    match way {
                        Way::Ready => {
                            let i = instance.unwrap();
                            if primary(ui, t("  ▶    Play  ", "  ▶    Jouer  "))
                                .on_hover_text(crate::trf!(
                                    "Open {} and join {}",
                                    "Ouvrir {} et rejoindre {}",
                                    i.name,
                                    server.address()
                                ))
                                .clicked()
                            {
                                *event = Some(Event::Join {
                                    instance: i.id.clone(),
                                    server: server.clone(),
                                });
                            }
                        }
                        way => {
                            if ui
                                .add_sized(play, Button::new(t("Copy address", "Copier")))
                                .on_hover_text(explain(way, instance))
                                .clicked()
                            {
                                *event = Some(copy(ui));
                            }
                        }
                    }
                    if let Some(Outcome::Online(info)) = &state {
                        signal(ui, info.latency);
                        if let Some((now, max)) = info.players {
                            ui.allocate_ui_with_layout(
                                vec2(96., 40.),
                                Layout::top_down(Align::Max),
                                |ui| {
                                    ui.set_width(96.);
                                    ui.spacing_mut().item_spacing.y = 2.;
                                    ui.label(RichText::new(when::group(now.into())).strong());
                                    ui.label(
                                        dim(
                                            ui,
                                            crate::trf!("of {}", "sur {}", when::group(max.into())),
                                        )
                                        .small(),
                                    );
                                },
                            )
                            .response
                            .on_hover_text(t("Players online", "Joueurs connectés"));
                        }
                    }
                });
            });
            if self.confirm.as_ref() == Some(&server.id) {
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(crate::trf!(
                        "Remove “{}” from your list?",
                        "Retirer « {} » de ta liste ?",
                        server.name
                    ));
                    if ui.button(t("Remove", "Supprimer")).clicked() {
                        self.confirm = None;
                        *event = Some(Event::Status(
                            self.edit(|list| {
                                list.retain(|s| s.id != server.id);
                                Ok(())
                            })
                            .map(|()| t("Server removed.", "Serveur retiré.").into()),
                        ));
                    }
                    if ui.button(t("Cancel", "Annuler")).clicked() {
                        self.confirm = None;
                    }
                });
            }
        });
    }

    fn detail(&self, ui: &mut Ui, server: &Server, state: Option<&Outcome>) {
        let quiet = |ui: &mut Ui, text: &str, hint: &str| {
            let r = ui.add(Label::new(dim(ui, text).size(13.)).truncate());
            if !hint.is_empty() {
                r.on_hover_text(hint);
            }
        };
        match state {
            None => quiet(ui, t("Checking…", "Vérification…"), ""),
            Some(Outcome::NotFound) => quiet(
                ui,
                t("Address not found", "Adresse introuvable"),
                t(
                    "Check the spelling and your connection.",
                    "Vérifie l’orthographe et ta connexion.",
                ),
            ),
            Some(Outcome::Silent) => quiet(
                ui,
                t("No answer", "Pas de réponse"),
                t(
                    "The server is closed or keeps its status private. You can still try to join.",
                    "Le serveur est fermé ou ne partage pas son état. Tu peux quand même essayer de le rejoindre.",
                ),
            ),
            Some(Outcome::Online(info)) => {
                let hint = if info.version.is_empty() {
                    server.address()
                } else {
                    format!("{}   ·   Bedrock {}", server.address(), info.version)
                };
                match message(ui, info) {
                    Some(job) => {
                        ui.add(Label::new(job).truncate()).on_hover_text(hint);
                    }
                    None => quiet(ui, &hint, ""),
                }
            }
        }
    }

    fn form(&mut self, ui: &mut Ui, event: &mut Option<Event>) {
        let Some(mut form) = self.form.take() else {
            return;
        };
        let editing = form.id.is_some();
        let mut keep = true;
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.strong(if editing {
                t("Edit this server", "Modifier ce serveur")
            } else {
                t("Add a server", "Ajouter un serveur")
            });
            let submitted = fields(ui, &mut form);
            if let Some(error) = &form.error {
                ui.colored_label(colors(ui).warn, error);
            }
            ui.horizontal(|ui| {
                let save = primary(
                    ui,
                    if editing {
                        t("Save", "Enregistrer")
                    } else {
                        t("Add", "Ajouter")
                    },
                );
                if save.clicked() || submitted {
                    match self.submit(&form) {
                        Ok(text) => {
                            keep = false;
                            *event = Some(Event::Status(Ok(text)));
                        }
                        Err(e) => {
                            form.error = Some(format!("{e:#}"));
                            form.focus = true;
                        }
                    }
                }
                if ui.button(t("Cancel", "Annuler")).clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape))
                {
                    keep = false;
                }
            });
            if !editing {
                self.suggestions(ui, event);
            }
        });
        if keep {
            self.form = Some(form);
        }
    }

    fn submit(&mut self, form: &Form) -> Result<String> {
        self.edit(|list| {
            insert(
                list,
                form.id.as_deref(),
                &form.name,
                &form.address,
                &form.port,
            )
        })?;
        Ok(if form.id.is_some() {
            t("Server saved.", "Serveur enregistré.")
        } else {
            t("Server added.", "Serveur ajouté.")
        }
        .into())
    }

    fn suggestions(&mut self, ui: &mut Ui, event: &mut Option<Event>) {
        let free: Vec<_> = SUGGESTIONS
            .iter()
            .filter(|(_, host)| !self.list.iter().any(|s| s.host == *host))
            .collect();
        if free.is_empty() {
            return;
        }
        ui.separator();
        ui.label(
            dim(
                ui,
                t(
                    "Public servers you may know. Velyx isn’t affiliated with them.",
                    "Des serveurs publics que tu connais peut-être. Velyx n’a aucun lien avec eux.",
                ),
            )
            .small(),
        );
        ui.horizontal_wrapped(|ui| {
            for (name, host) in free {
                if ui
                    .button(format!("+   {name}"))
                    .on_hover_text(*host)
                    .clicked()
                {
                    let result = self
                        .edit(|list| insert(list, None, name, host, ""))
                        .map(|()| crate::trf!("{name} added.", "{name} ajouté."));
                    *event = Some(Event::Status(result));
                }
            }
        });
    }

    fn empty(&mut self, ui: &mut Ui, event: &mut Option<Event>) {
        ui.label(dim(
            ui,
            t(
                "See who is online and join in one click.",
                "Vois qui est en ligne et rejoins la partie en un clic.",
            ),
        ));
        ui.add_space(6.);
        let mut form = self.form.take().unwrap_or_default();
        card(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                server_tile(ui, None);
                ui.add_space(3.);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.;
                    ui.label(
                        RichText::new(t("Add your first server", "Ajoute ton premier serveur"))
                            .strong()
                            .size(18.),
                    );
                    ui.label(dim(
                        ui,
                        t(
                            "Paste its address, for example play.example.net or play.example.net:19133.",
                            "Colle son adresse, par exemple play.exemple.net ou play.exemple.net:19133.",
                        ),
                    ));
                });
            });
            ui.add_space(4.);
            let submitted = fields(ui, &mut form);
            if let Some(error) = &form.error {
                ui.colored_label(colors(ui).warn, error);
            }
            if primary(ui, t("Add", "Ajouter")).clicked() || submitted {
                match self.submit(&form) {
                    Ok(text) => {
                        form = Form::default();
                        *event = Some(Event::Status(Ok(text)));
                    }
                    Err(e) => {
form.error = Some(format!("{e:#}"));
form.focus = true;
}
                }
            }
            self.suggestions(ui, event);
        });
        if self.list.is_empty() {
            self.form = Some(form);
        }
    }

    /// Up to `count` favourites for the home page.
    pub fn tiles(&self, ui: &mut Ui, count: usize, width: f32, games: &Games) -> Option<Event> {
        let mut event = None;
        let instance = games.choice(&self.book.data.instance);
        for server in self.list.iter().take(count) {
            let state = self.state(server);
            let (text, live) = match state {
                None => (t("Checking…", "Vérification…").to_owned(), false),
                Some(Outcome::NotFound | Outcome::Silent) => {
                    (t("No answer", "Pas de réponse").into(), false)
                }
                Some(Outcome::Online(info)) => (
                    match info.players {
                        Some((1, _)) => t("1 player", "1 joueur").into(),
                        Some((n, _)) => {
                            crate::trf!("{} players", "{} joueurs", when::group(n.into()))
                        }
                        None => t("Online", "En ligne").into(),
                    },
                    true,
                ),
            };
            let ready = games.way(instance, server) == Way::Ready;
            let (open, play) = shortcut(ui, width, Mark::Dot(live), &server.name, &text, ready);
            if play.is_some_and(|r| {
                r.on_hover_text(crate::trf!(
                    "Join with {}",
                    "Rejoindre avec {}",
                    instance.map_or("", |i| &i.name)
                ))
                .clicked()
            }) {
                event = instance.map(|i| Event::Join {
                    instance: i.id.clone(),
                    server: server.clone(),
                });
            } else if open.clicked() {
                event = Some(Event::Page);
            }
        }
        event
    }

    /// The instance and the joinable servers, for the command palette.
    pub fn joinable<'a>(&'a self, games: &'a Games) -> Option<(&'a Instance, Vec<&'a Server>)> {
        let instance = games.choice(&self.book.data.instance)?;
        let list = self
            .list
            .iter()
            .filter(|s| games.way(Some(instance), s) == Way::Ready)
            .collect();
        Some((instance, list))
    }
}

fn explain(way: Way, instance: Option<&Instance>) -> String {
    let name = instance.map_or("", |i| &i.name);
    match way {
        Way::Ready => String::new(),
        Way::NoInstance => t(
            "Create an instance to join a server from here.",
            "Crée une instance pour rejoindre un serveur depuis cette page.",
        )
        .into(),
        Way::Running => crate::trf!(
            "{name} is already open. Copy the address and add it in the game’s Servers tab.",
            "{name} est déjà ouverte. Copie l’adresse et ajoute-la dans l’onglet Serveurs du jeu."
        ),
        Way::Uwp => crate::trf!(
            "{name} uses the older Windows format (UWP), which Velyx can’t send to a server. Copy the address and add it in the game’s Servers tab.",
            "{name} utilise l’ancien format Windows (UWP), que Velyx ne peut pas diriger vers un serveur. Copie l’adresse et ajoute-la dans l’onglet Serveurs du jeu."
        ),
        Way::Ipv6 => t(
            "Minecraft can’t be sent to this kind of address. Copy it and add it in the game’s Servers tab.",
            "Minecraft ne peut pas être dirigé vers ce type d’adresse. Copie-la et ajoute-la dans l’onglet Serveurs du jeu.",
        )
        .into(),
    }
}

/// Address, port and name. True when Enter is pressed in one of them.
fn fields(ui: &mut Ui, form: &mut Form) -> bool {
    let mut submitted = false;
    let mut enter = |ui: &Ui, r: &Response| {
        submitted |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    };
    let wide = (ui.available_width() - 104. - 10. * 2.) / 2.;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(wide);
            ui.label(dim(ui, t("Address", "Adresse")).small());
            let r = field(
                ui,
                &mut form.address,
                300,
                t("play.example.net", "play.exemple.net"),
            );
            enter(ui, &r);
            if std::mem::take(&mut form.focus) {
                r.request_focus();
            }
            if r.changed() {
                form.error = None;
            }
        });
        ui.vertical(|ui| {
            ui.set_width(104.);
            ui.label(dim(ui, "Port").small());
            let r = field(ui, &mut form.port, 5, "19132");
            enter(ui, &r);
        });
        ui.vertical(|ui| {
            ui.set_width(wide);
            ui.label(dim(ui, t("Name (optional)", "Nom (facultatif)")).small());
            let r = field(
                ui,
                &mut form.name,
                40,
                t("Friends’ server", "Serveur des copains"),
            );
            enter(ui, &r);
        });
    });
    submitted
}

/// The server's own message in its colours, limited to glyphs that exist here.
fn message(ui: &Ui, info: &Info) -> Option<text::LayoutJob> {
    let font = FontId::proportional(13.);
    let c = colors(ui);
    let mut job = text::LayoutJob::default();
    for span in &info.motd {
        let text: String = ui.fonts(|f| {
            span.text
                .chars()
                .filter(|&ch| ch == ' ' || f.has_glyph(&font, ch))
                .collect()
        });
        let color = span.color.map_or(c.muted, |[r, g, b]| {
            legible(egui::Color32::from_rgb(r, g, b), c.panel, c.text)
        });
        job.append(&text, 0., TextFormat::simple(font.clone(), color));
    }
    (!job.text.trim().is_empty()).then_some(job)
}

/// Refuse a link that this instance would not receive. The page already hides
/// Play in these cases, but the game can start in the meantime.
pub fn check(instance: &Instance, server: &Server) -> Result<String> {
    match way(Some(instance), false, server) {
        Way::Ready => server.link(),
        other => bail!(explain(other, Some(instance))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(host: &str, port: u16) -> Server {
        Server {
            id: "a".into(),
            name: "A".into(),
            host: host.into(),
            port,
        }
    }

    #[test]
    fn addresses_are_split_normalised_and_validated() {
        for (raw, field, host, port) in [
            (" Play.Example.net ", None, "play.example.net", 19132),
            ("play.example.net.", None, "play.example.net", 19132),
            ("play.example.net:19133", Some(4), "play.example.net", 19133),
            ("play.example.net", Some(19140), "play.example.net", 19140),
            ("localhost", None, "localhost", 19132),
            ("10.0.0.2:65535", None, "10.0.0.2", 65535),
            ("2001:DB8::1", None, "2001:db8::1", 19132),
            ("[::1]:19133", None, "::1", 19133),
            ("[::1]", Some(5), "::1", 5),
        ] {
            assert_eq!(parse(raw, field).unwrap(), (host.into(), port), "{raw}");
        }
        for bad in [
            "",
            "a b",
            "a|b",
            "a\nb",
            "a\0",
            "-a.net",
            "a-.net",
            "a..b",
            ".net",
            "1.2.3",
            "300.1.1.1",
            "https://a.net",
            "minecraft://a",
            "a.net/x",
            "a.net:0",
            "a.net:65536",
            "a.net:+80",
            "a.net:",
            "a.net:1:2",
            "[::1",
            "[a.net]:1",
            "[::1]19132",
            "été.net",
            "a.net?x=1",
            "a&b.net",
            "a%20b.net",
            "\"a\"",
            &"a".repeat(64),
            &"a.".repeat(140),
        ] {
            assert!(parse(bad, None).is_err(), "{bad}");
        }
        assert!(parse("a.net", Some(0)).is_err());
    }

    #[test]
    fn join_links_only_carry_an_address_and_a_port() {
        assert_eq!(
            server("play.example.net", 19133).link().unwrap(),
            "minecraft://connect/?serverUrl=play.example.net&serverPort=19133"
        );
        assert_eq!(encode("::1 &é"), "%3A%3A1%20%26%C3%A9");
        for host in ["a.net&serverPort=1", "a.net\" --x", "a b", ""] {
            assert!(server(host, 19132).link().is_err());
        }
        assert_eq!(server("a.net", 19132).address(), "a.net");
        assert_eq!(server("::1", 5).address(), "[::1]:5");
    }

    #[test]
    fn play_is_offered_only_where_the_link_reaches_the_chosen_game() {
        let gdk = Instance::new("one".into(), "One".into(), "1".into(), Kind::Gdk);
        let uwp = Instance::new("two".into(), "Two".into(), "1".into(), Kind::Uwp);
        let s = server("a.net", 19132);
        assert_eq!(way(Some(&gdk), false, &s), Way::Ready);
        assert_eq!(way(Some(&gdk), true, &s), Way::Running);
        assert_eq!(way(Some(&uwp), false, &s), Way::Uwp);
        assert_eq!(way(None, false, &s), Way::NoInstance);
        assert_eq!(way(Some(&gdk), false, &server("::1", 1)), Way::Ipv6);
        assert!(check(&gdk, &s).is_ok() && check(&uwp, &s).is_err());
    }

    #[test]
    fn the_list_survives_edits_restarts_and_unreadable_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = Servers::new(dir.path());
        page.edit(|l| insert(l, None, "", "A.net", "")).unwrap();
        page.edit(|l| insert(l, None, "B\u{7}", "b.net:7", ""))
            .unwrap();
        assert!(
            page.edit(|l| insert(l, None, "again", "a.net", "19132"))
                .is_err()
        );
        assert!(
            page.edit(|l| insert(l, None, "x", "x.net", "port"))
                .is_err()
        );
        let id = page.list[0].id.clone();
        assert_ne!(id, page.list[1].id);
        page.edit(|l| insert(l, Some(&id), "First", "a.net", ""))
            .unwrap();
        page.edit(|l| {
            l.swap(0, 1);
            Ok(())
        })
        .unwrap();
        let page = Servers::new(dir.path());
        let names: Vec<_> = page.list.iter().map(|s| (&*s.name, s.port)).collect();
        assert_eq!(names, [("B", 7), ("First", 19132)]);

        std::fs::write(
            dir.path().join("servers.json"),
            r#"{"version":1,"servers":[{"host":"ok.net"},{"host":"a|b"},7,{"host":"ok.net","port":19132},{"host":"c.net","port":70000},{"id":"x","name":" ","host":"d.net"},{"id":"x","host":"e.net"}]}"#,
        )
        .unwrap();
        let mut page = Servers::new(dir.path());
        let hosts: Vec<_> = page.list.iter().map(|s| s.host.as_str()).collect();
        assert_eq!(hosts, ["ok.net", "d.net", "e.net"]);
        // Rows from a mistaken edit by hand stay there to be corrected.
        page.edit(|_| Ok(())).unwrap();
        let text = std::fs::read_to_string(dir.path().join("servers.json")).unwrap();
        assert!(text.contains("a|b") && text.contains("70000"));
        assert_ne!(page.list[1].id, page.list[2].id);
        assert_eq!(page.list[1].name, "d.net");
        std::fs::write(dir.path().join("servers.json"), "{").unwrap();
        let page = Servers::new(dir.path());
        assert!(page.list.is_empty() && page.book.notice.is_some());
        assert!(dir.path().join("servers.damaged-1.json").is_file());
    }

    #[test]
    fn answers_for_a_changed_address_are_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = Servers::new(dir.path());
        page.edit(|l| insert(l, None, "A", "a.net", "")).unwrap();
        let s = page.list[0].clone();
        let state = State {
            host: "a.net".into(),
            port: 19132,
            outcome: Outcome::Silent,
        };
        page.states.insert(s.id.clone(), state);
        assert_eq!(page.state(&s), Some(&Outcome::Silent));
        page.edit(|l| insert(l, Some(&s.id), "A", "b.net", ""))
            .unwrap();
        assert_eq!(page.state(&page.list[0].clone()), None);
    }

    #[test]
    fn hidden_pages_contact_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let mut page = Servers::new(dir.path());
        let ctx = Context::default();
        page.tick(&ctx, usize::MAX);
        assert!(page.task.is_none(), "an empty list has nobody to ask");
        page.edit(|l| insert(l, None, "A", "127.0.0.1", "9"))
            .unwrap();
        page.tick(&ctx, 0);
        assert!(page.task.is_none());
        page.tick(&ctx, 2);
        assert!(page.task.is_some());
    }
}
