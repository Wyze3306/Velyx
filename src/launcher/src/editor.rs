use crate::{
    files,
    i18n::t,
    model::{Instance, read, write},
    platform,
    style::*,
};
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, RichText, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use velyx_client_core::{PROFILES, STARTERS};

#[derive(Deserialize)]
struct Module {
    id: String,
    name: String,
    description: String,
    category: String,
    keybind: Value,
    permissions: Vec<String>,
    #[serde(rename = "needsGame")]
    needs_game: bool,
    #[serde(rename = "needsEntities")]
    needs_entities: bool,
    dependency: String,
    unavailable: bool,
    settings: Vec<Setting>,
}
#[derive(Deserialize)]
struct Setting {
    id: String,
    label: String,
    value: Value,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    min: f64,
    #[serde(default)]
    max: f64,
    #[serde(default)]
    color: bool,
    #[serde(default)]
    unit: String,
}
static CATALOG: LazyLock<Vec<Module>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../client-core/modules.json")).unwrap());
static FR: LazyLock<HashMap<String, String>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../../../assets/lang/fr.json")).unwrap());
fn tr(s: &str) -> &str {
    if crate::i18n::english() {
        s
    } else {
        FR.get(s).map(String::as_str).unwrap_or(s)
    }
}

impl Module {
    fn requirement(&self) -> Option<&str> {
        if self.unavailable {
            return Some(t(
                "Unavailable in this version because player states are missing.",
                "Indisponible sur cette version du client. Les états du joueur ne sont pas fournis.",
            ));
        }
        match self.dependency.as_str() {
            "the mouse hook" => Some(t(
                "Requires in-game mouse support.",
                "Nécessite la prise en charge de la souris en jeu.",
            )),
            "the damage hook" => Some(t(
                "Requires a compatibility pack that detects damage.",
                "Nécessite la détection des dégâts par le pack de compatibilité.",
            )),
            "the attack hook" => Some(t(
                "Requires a compatibility pack that detects attacks.",
                "Nécessite la détection des attaques par le pack de compatibilité.",
            )),
            "the FOV hook" => Some(t(
                "Requires a compatibility pack that supports field of view changes.",
                "Nécessite la prise en charge du champ de vision par le pack de compatibilité.",
            )),
            "the perspective hook" => Some(t(
                "Requires a compatibility pack with camera support.",
                "Nécessite la prise en charge de la caméra par le pack de compatibilité.",
            )),
            "the player or Always on mode" => Some(t(
                "Choose Always on if player data is unavailable.",
                "Sans données du joueur, utilise le mode toujours actif.",
            )),
            "" if self.needs_entities => Some(t(
                "Requires entity and player data.",
                "Nécessite les données des entités et du joueur.",
            )),
            "" if self.needs_game => Some(t(
                "Requires a compatibility pack and an active game.",
                "Nécessite un pack de compatibilité et une partie en cours.",
            )),
            "" => None,
            other => Some(other),
        }
    }
}

fn key_name(code: i64) -> String {
    match code {
        0 => t("None", "Aucune").into(),
        1 => t("Left click", "Clic gauche").into(),
        2 => t("Right click", "Clic droit").into(),
        4 => t("Middle click", "Clic milieu").into(),
        5 | 6 => crate::trf!("Mouse {}", "Souris {}", code - 1),
        8 => t("Backspace", "Retour").into(),
        9 => "Tab".into(),
        13 => t("Enter", "Entrée").into(),
        16 => t("Shift", "Maj").into(),
        17 => "Ctrl".into(),
        18 => "Alt".into(),
        20 => t("Caps Lock", "Verr. maj").into(),
        27 => t("Esc", "Échap").into(),
        32 => t("Space", "Espace").into(),
        33 => t("Page Up", "Page préc.").into(),
        34 => t("Page Down", "Page suiv.").into(),
        35 => t("End", "Fin").into(),
        36 => t("Home", "Début").into(),
        37..=40 => [
            t("Left", "Gauche"),
            t("Up", "Haut"),
            t("Right", "Droite"),
            t("Down", "Bas"),
        ][(code - 37) as usize]
            .into(),
        45 => t("Insert", "Inser").into(),
        46 => t("Delete", "Suppr").into(),
        48..=57 | 65..=90 => (code as u8 as char).to_string(),
        96..=105 => crate::trf!("Numpad {}", "Pavé {}", code - 96),
        112..=135 => format!("F{}", code - 111),
        160..=165 => [
            t("Left Shift", "Maj G"),
            t("Right Shift", "Maj D"),
            t("Left Ctrl", "Ctrl G"),
            t("Right Ctrl", "Ctrl D"),
            t("Left Alt", "Alt G"),
            t("Right Alt", "Alt D"),
        ][(code - 160) as usize]
            .into(),
        _ => format!("VK {code}"),
    }
}

fn bind(ui: &mut Ui, v: &mut Value) {
    let mut key = v["key"].as_i64().unwrap_or_default();
    let before = key;
    egui::ComboBox::from_id_salt("key")
        .width(91.)
        .selected_text(key_name(key))
        .show_ui(ui, |ui| {
            let keys = [0, 32, 16, 17, 18, 9, 13, 27, 8, 20, 45, 46];
            for code in keys
                .into_iter()
                .chain(65..=90)
                .chain(48..=57)
                .chain(112..=135)
                .chain(33..=40)
                .chain(96..=105)
                .chain(160..=165)
            {
                ui.selectable_value(&mut key, code, key_name(code));
            }
            ui.add(egui::DragValue::new(&mut key).range(0..=255).prefix("VK "))
                .on_hover_text(t(
                    "Custom Windows virtual key code",
                    "Code de touche Windows personnalisé",
                ));
        });
    if key != before {
        v["key"] = json!(key);
    }
    for (id, text) in [
        ("ctrl", "Ctrl"),
        ("alt", "Alt"),
        ("shift", t("Shift", "Maj")),
    ] {
        let mut state = v[id].as_bool().unwrap_or(false);
        if ui.checkbox(&mut state, text).changed() {
            v[id] = json!(state);
        }
    }
}

fn control(ui: &mut Ui, s: &Setting, v: &mut Value) {
    let label = tr(&s.label);
    if s.value.is_boolean() {
        let mut on = v.as_bool().unwrap_or_default();
        if ui.checkbox(&mut on, label).changed() {
            *v = json!(on);
        }
    } else if s.value.is_number() {
        let mut n = v.as_f64().unwrap_or_default();
        let slider = egui::Slider::new(&mut n, s.min..=s.max).suffix(&s.unit);
        ui.label(label);
        let int = s.value.is_i64();
        if ui
            .add(if int { slider.integer() } else { slider })
            .changed()
        {
            *v = if int { json!(n as i64) } else { json!(n) };
        }
    } else if s.value.is_string() {
        ui.label(label);
        let mut text = v.as_str().unwrap_or_default().to_owned();
        if !s.options.is_empty() {
            egui::ComboBox::from_id_salt(&s.id)
                .selected_text(tr(&text))
                .show_ui(ui, |ui| {
                    for opt in &s.options {
                        ui.selectable_value(&mut text, opt.clone(), tr(opt));
                    }
                });
        } else if s.color {
            let mut color = velyx_client_core::rgba(&text).unwrap_or([255; 4]);
            if ui
                .color_edit_button_srgba_unmultiplied(&mut color)
                .changed()
            {
                text = format!("#{:08X}", u32::from_be_bytes(color));
            }
            ui.monospace(&text);
        } else {
            ui.text_edit_singleline(&mut text);
        }
        *v = json!(text);
    } else if s.value.get("key").is_some() {
        ui.label(label);
        bind(ui, v);
    } else {
        ui.label(label);
        for axis in ["x", "y"] {
            let mut value = v[axis].as_f64().unwrap_or_default() * 100.;
            if ui
                .add(
                    egui::DragValue::new(&mut value)
                        .range(0.0..=100.0)
                        .speed(0.25)
                        .prefix(format!("{axis} "))
                        .suffix(" %"),
                )
                .changed()
            {
                v[axis] = json!(value / 100.);
            }
        }
    }
}

pub fn profiles(root: &Path, i: &Instance) -> Vec<String> {
    let mut names: Vec<_> = PROFILES.iter().map(|s| s.to_string()).collect();
    let dir = i.client(root).join("profiles");
    let dir = if dir.exists() {
        dir
    } else if i.payload(root).join("profiles").is_dir() {
        i.payload(root).join("profiles")
    } else {
        root.join("profiles")
    };
    if let Ok(entries) = dir.read_dir() {
        for e in entries.flatten() {
            if e.path().join("profile.json").is_file()
                && let Ok(name) = e.file_name().into_string()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
    }
    names
}

// A quick setup edits the same document as the advanced inspector. Leave
// unrelated modules, custom settings, HUD positions and server rules alone.
#[derive(Clone, Copy)]
struct Setup {
    title: &'static str,
    active: u16,
    background: u16,
    menu: u16,
    battery: bool,
}
fn setups() -> [Setup; 3] {
    [
        Setup {
            title: t("Smooth", "Fluidité"),
            active: 120,
            background: 30,
            menu: 60,
            battery: false,
        },
        Setup {
            title: t("Multi-window", "Plusieurs fenêtres"),
            active: 90,
            background: 10,
            menu: 30,
            battery: false,
        },
        Setup {
            title: t("Battery saver", "Autonomie"),
            active: 60,
            background: 15,
            menu: 30,
            battery: true,
        },
    ]
}

fn quick() -> [(&'static str, &'static str, &'static str); 6] {
    [
        (
            "fps",
            t("FPS counter", "Compteur de FPS"),
            t(
                "See your frame rate as you play.",
                "Affiche la fluidité du jeu.",
            ),
        ),
        (
            "crosshair",
            t("Crosshair", "Viseur"),
            t(
                "Add a marker to the center of the screen.",
                "Ajoute un repère au centre de l’écran.",
            ),
        ),
        (
            "keystrokes",
            t("Keystrokes", "Touches"),
            t(
                "Show which keys you press.",
                "Montre les touches que tu utilises.",
            ),
        ),
        (
            "fullbright",
            t("Fullbright", "Clarté"),
            t("Brighten dark areas.", "Éclaircit les zones sombres."),
        ),
        (
            "streamer_mode",
            t("Streamer mode", "Mode streamer"),
            t(
                "Hide personal details on the HUD.",
                "Masque les infos personnelles du HUD.",
            ),
        ),
        (
            "accessibility",
            t("Large text", "Lecture facile"),
            t(
                "Make text in the client easier to read.",
                "Agrandit le texte du client.",
            ),
        ),
    ]
}

pub(super) fn patch_module(
    doc: &mut Value,
    id: &str,
    enabled: bool,
    settings: Value,
) -> Result<()> {
    let row = &mut doc["modules"][id];
    ensure!(
        row.is_object() || row.is_null(),
        crate::trf!(
            "Can’t read module {id}. Switch to Advanced mode.",
            "Module {id} illisible. Ouvre le mode Avancé."
        )
    );
    ensure!(
        row["keybind"]["mode"].as_i64().unwrap_or_default() == 0,
        crate::trf!(
            "Module {id} uses a temporary keybind. Choose Toggle in Advanced mode.",
            "Le module {id} utilise un raccourci temporaire. Choisis « Basculer » en mode Avancé."
        )
    );
    if let Some(fields) = settings.as_object() {
        ensure!(
            row["settings"].is_object() || row["settings"].is_null(),
            crate::trf!(
                "Can’t read settings for {id}.",
                "Réglages de {id} illisibles."
            )
        );
        for (k, v) in fields {
            row["settings"][k] = v.clone();
        }
    }
    row["enabled"] = json!(enabled);
    Ok(())
}

fn java_motion(doc: &mut Value) -> Result<String> {
    let mut next = doc.clone();
    patch_module(
        &mut next,
        "crosshair",
        true,
        json!({"javaAttackIndicator": true, "attackSwing": true}),
    )?;
    patch_module(
        &mut next,
        "java_dynamic_fov",
        true,
        json!({"javaTiming": true}),
    )?;
    *doc = next;
    Ok(t(
        "Java-style crosshair and sprint are ready. Save the profile to apply them.",
        "Viseur et sprint Java prêts. Enregistre le profil pour les appliquer.",
    )
    .into())
}

pub(super) fn apply_setup(doc: &mut Value, index: usize) -> Result<()> {
    setups()
        .get(index)
        .context(t(
            "Unknown performance preset",
            "Profil de performances inconnu",
        ))?
        .apply(doc)
}

impl Setup {
    fn apply(self, doc: &mut Value) -> Result<()> {
        let mut next = doc.clone();
        patch_module(
            &mut next,
            "frame_limiter",
            true,
            json!({
                "limit":self.active, "capUnfocused":true, "unfocusedLimit":self.background,
                "capInMenus":true, "menuLimit":self.menu,"matchDisplay":false, "precise":!self.battery && self.background != 10
            }),
        )?;
        patch_module(
            &mut next,
            "performance_mode",
            true,
            json!({
                "trigger":"Automatic", "dropBelow":45, "restoreAbove":55,
                "disableBlur":true, "disableShadows":true
            }),
        )?;
        patch_module(
            &mut next,
            "battery_mode",
            self.battery,
            if self.battery {
                json!({"autoDetect":true,"limit":40,"cutEffects":true})
            } else {
                Value::Null
            },
        )?;
        *doc = next;
        Ok(())
    }
}

impl Editor {
    fn java_controls(&mut self, ui: &mut Ui, root: &Path) -> Option<Result<String>> {
        let mut result = None;
        ui.label(dim(ui, t("Animate your hand, held items and steps in first person. Enable the pack in Global Resources in Minecraft.", "Main, objet tenu et marche en vue subjective. Active le pack dans les ressources globales du jeu.")).small());
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Import pack", "Importer le pack")).clicked() {
                result = Some(crate::java::export(root));
            }
            if ui.button(t("Enable crosshair and sprint", "Activer le viseur et le sprint")).on_hover_text(t("Show a marker after each click and enable dynamic FOV on supported versions.", "Repère visuel après un clic et champ de vision dynamique si ta version est compatible.")).clicked() {
                result = Some(java_motion(&mut self.document));
            }
        });
        result
    }

    pub fn simple(&mut self, ui: &mut Ui, root: &Path, i: &Instance) -> Option<Result<String>> {
        let mut result = None;
        ui.horizontal(|ui| {
            ui.label(dim(
                ui,
                crate::trf!(
                    "Startup profile   ·   {}",
                    "Profil de démarrage   ·   {}",
                    self.profile
                ),
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(self.dirty(), |ui| {
                    if primary(ui, t("Save", "Enregistrer")).clicked() {
                        result = Some(self.save(root, i).map(|_| {
                            t(
                                "Ready for your next game.",
                                "C’est prêt pour ta prochaine partie.",
                            )
                            .into()
                        }));
                    }
                });
            });
        });
        egui::ScrollArea::vertical().id_salt("simple").show(ui, |ui| {
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("Performance", "Performances"));
                ui.label(dim(ui, t("Choose your FPS limits. Menu effects adjust when the game slows down.", "Choisis tes limites de FPS. Les effets du menu s’adaptent quand le jeu ralentit.")));
                let row = &self.document["modules"]["frame_limiter"];
                let current = &row["settings"];
                let limit = if row["enabled"]==true && current["matchDisplay"]!=true && current["capUnfocused"]!=false {
                    Some((current["limit"].as_u64().unwrap_or(120),current["unfocusedLimit"].as_u64().unwrap_or(20)))
                } else {None};
                ui.columns(3,|columns| {
                    for (col, setup) in columns.iter_mut().zip(setups()) {
                        let selected = limit == Some((setup.active as u64, setup.background as u64));
                        let c = colors(col);
                        let name = RichText::new(setup.title).size(16.).color(if selected {c.accent} else {c.text});
                        let response = col.add_sized([col.available_width(),40.],egui::Button::new(name).selected(selected).corner_radius(10))
                            .on_hover_text(if setup.battery {t("40 FPS on battery and 30 in menus.", "40 FPS sur batterie et 30 dans les menus.")}else if setup.background==10 {t("30 FPS in menus. Ideal for running multiple windows.", "30 FPS dans les menus. Idéal pour plusieurs fenêtres.")} else {t("60 FPS in menus.", "60 FPS dans les menus.")});
                        if response.clicked() {
                            result = Some(setup.apply(&mut self.document).map(|_| crate::trf!("{} · Save to apply your changes.", "{} · Enregistre pour appliquer tes changements.", setup.title)));
                        }
                        col.vertical_centered(|ui| {
                            ui.label(dim(ui, crate::trf!("{} in game  ·  {} in the background", "{} en jeu  ·  {} en fond",setup.active,setup.background)).size(13.));
                        });
                    }
                });
                ui.add_space(2.);
            });
            ui.add_space(3.);
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("My essentials", "Mes essentiels"));
                for pair in quick().as_chunks::<2>().0 {
                    ui.columns(2, |cols| {
                        for (col,&(id,title,hint)) in cols.iter_mut().zip(pair) {
                            col.push_id(id, |ui| {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    let mut on = self.document["modules"][id]["enabled"]==true;
                                    let changed = toggle(ui, &mut on, title).changed();
                                    let label = ui.vertical(|ui| {
                                        ui.set_width(ui.available_width());
                                        ui.set_min_height(44.);
                                        ui.spacing_mut().item_spacing.y = 3.;
                                        ui.strong(title);
                                        ui.label(dim(ui, hint).small());
                                    });
                                    let pressed = ui.interact(label.response.rect, ui.id().with("toggle_label"), egui::Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                                    if changed || pressed {
                                        if !changed { on = !on; }
                                        result = Some(patch_module(&mut self.document,id,on,Value::Null).map(|_|String::new()));
                                    }
                                });
                            });
                        }
                    });
                }
            });
            card(ui).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.heading(t("Java animations", "Animations Java"));
                if let Some(action) = self.java_controls(ui, root) { result = Some(action); }
            });
            ui.label(dim(ui, t("Switch to Advanced mode to fine-tune settings or create more profiles.", "Pour régler chaque détail ou créer d’autres profils, passe en mode Avancé.")).small());
        });
        result
    }
}

pub struct Editor {
    pub id: String,
    pub profile: String,
    file: PathBuf,
    original: Option<Value>,
    document: Value,
    selected: usize,
    query: String,
    category: String,
    new_name: String,
    pub picker: crate::shaders::Picker,
}
impl Editor {
    pub fn open(root: &Path, i: &Instance, name: &str) -> Result<Self> {
        ensure!(
            profiles(root, i).iter().any(|n| n == name),
            t("Unknown profile", "Profil inconnu")
        );
        ensure!(
            platform::pid(root, i, &platform::processes()?).is_none(),
            t("This instance is running.", "Instance ouverte")
        );
        files::seed_client(root, i)?;
        let file = i
            .client(root)
            .join("profiles")
            .join(name)
            .join("profile.json");
        files::managed(
            file.parent()
                .context(t("Invalid profile", "Profil invalide"))?,
        )?;
        let original = read::<Value>(&file)?;
        let document = original.clone().unwrap_or_else(|| STARTERS[name].clone());
        ensure!(
            document["modules"].is_object(),
            t(
                "The profile file is damaged.",
                "Le fichier du profil est endommagé."
            )
        );
        Ok(Self {
            id: i.id.clone(),
            profile: name.into(),
            file,
            original,
            document,
            selected: 1,
            query: String::new(),
            category: "All".into(),
            new_name: String::new(),
            picker: Default::default(),
        })
    }

    fn baseline(&self) -> &Value {
        self.original
            .as_ref()
            .unwrap_or_else(|| &STARTERS[&self.profile])
    }

    pub fn shaders(&mut self, ui: &mut Ui) -> Option<Result<String>> {
        self.picker.show(ui, &mut self.document)
    }

    pub fn poll_shader(&mut self) -> Option<Result<String>> {
        self.picker.poll(&mut self.document)
    }

    pub fn dirty(&self) -> bool {
        &self.document != self.baseline()
    }

    pub fn discard(&mut self) {
        self.document = self.baseline().clone();
    }

    fn duplicate(&mut self, root: &Path, i: &Instance) -> Result<String> {
        let name = self.new_name.trim().to_owned();
        ensure!(
            !name.is_empty()
                && name.chars().count() <= 48
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || " _-()".contains(c)),
            t(
                "Use 1 to 48 letters, numbers, spaces, underscores, hyphens or parentheses.",
                "Utilise un nom de 1 à 48 caractères, sans ponctuation spéciale."
            )
        );
        let upper = name.to_ascii_uppercase();
        ensure!(
            !matches!(upper.as_str(), "CON" | "NUL" | "AUX" | "PRN")
                && !(upper.len() == 4
                    && (upper.starts_with("COM") || upper.starts_with("LPT"))
                    && upper.as_bytes()[3].is_ascii_digit()),
            t("Windows reserves this name.", "Nom réservé par Windows.")
        );
        ensure!(
            !profiles(root, i)
                .iter()
                .any(|p| p.to_lowercase() == name.to_lowercase()),
            t("This profile already exists.", "Ce profil existe déjà.")
        );
        ensure!(
            i.id == self.id && platform::pid(root, i, &platform::processes()?).is_none(),
            t(
                "Close this instance before copying the profile.",
                "Ferme cette instance avant de dupliquer le profil."
            )
        );
        let mut document = self.document.clone();
        let meta = document
            .get_mut("profile")
            .filter(|p| p.is_object())
            .context(t(
                "Invalid profile metadata",
                "Métadonnées de profil invalides",
            ))?;
        meta["name"] = json!(name);
        meta["isDefault"] = json!(false);
        meta["autoSwitch"] = json!(false);
        meta["serverMatches"] = json!([]);
        meta["modifiedAt"] = json!(crate::model::now());
        let dir = i.client(root).join("profiles");
        files::managed(&dir)?;
        std::fs::create_dir_all(&dir)?;
        let dest = dir.join(&name);
        let temp = tempfile::tempdir_in(&dir)?;
        write(
            &temp.path().join("profile.json"),
            &serde_json::to_vec_pretty(&document)?,
        )?;
        ensure!(
            !dest.try_exists()?,
            t(
                "This profile folder is already in use.",
                "Dossier de profil déjà utilisé."
            )
        );
        std::fs::rename(temp.path(), &dest)?;
        self.file = dest.join("profile.json");
        self.original = Some(document.clone());
        self.document = document;
        self.profile = name;
        self.new_name.clear();
        Ok(t(
            "Copy created. Select it in Manage to load it at launch.",
            "Copie créée. Choisis-la dans Gérer pour la charger au lancement.",
        )
        .into())
    }

    fn save(&mut self, root: &Path, i: &Instance) -> Result<()> {
        ensure!(
            i.id == self.id && platform::pid(root, i, &platform::processes()?).is_none(),
            t(
                "Close this instance before saving.",
                "Ferme cette instance avant d’enregistrer."
            )
        );
        ensure!(
            read::<Value>(&self.file)? == self.original,
            t(
                "The profile changed on disk. Reopen it to load the latest changes.",
                "Le profil a changé sur le disque. Rouvre-le pour récupérer les modifications."
            )
        );
        if let Some(old) = &self.original {
            write(
                &self.file.with_file_name("profile.before-launcher.json"),
                &serde_json::to_vec_pretty(old)?,
            )?;
        }
        let profile = self
            .document
            .get_mut("profile")
            .filter(|p| p.is_object())
            .context(t(
                "Invalid profile metadata",
                "Métadonnées de profil invalides",
            ))?;
        profile["modifiedAt"] = json!(crate::model::now());
        write(&self.file, &serde_json::to_vec_pretty(&self.document)?)?;
        self.original = Some(self.document.clone());
        Ok(())
    }

    pub fn show(&mut self, ui: &mut Ui, root: &Path, i: &Instance) -> Option<Result<String>> {
        let mut result = None;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(220.)
                    .hint_text(t("Module or setting…", "Module ou réglage…")),
            );
            egui::ComboBox::from_id_salt("category")
                .selected_text(tr(&self.category))
                .show_ui(ui, |ui| {
                    for cat in [
                        "All", "HUD", "Movement", "Combat", "Render", "Utility", "Client",
                    ] {
                        ui.selectable_value(&mut self.category, cat.to_owned(), tr(cat));
                    }
                });
            ui.menu_button(t("Profile", "Profil"), |ui| {
                ui.set_width(338.);
                ui.strong(t("Performance", "Performances"));
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding.x = 6.;
                    for setup in setups() {
                        if ui.button(setup.title).clicked() {
                            result = Some(setup.apply(&mut self.document).map(|_| {
                                crate::trf!(
                                    "{} · Remember to save your profile.",
                                    "{} · Pense à enregistrer le profil.",
                                    setup.title
                                )
                            }));
                            ui.close_menu();
                        }
                    }
                });
                ui.separator();
                ui.strong(t("Java animations", "Animations Java"));
                if let Some(action) = self.java_controls(ui, root) {
                    result = Some(action);
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .button(t(
                        "Import Fullbright from Patcher",
                        "Importer Fullbright depuis Patcher",
                    ))
                    .clicked()
                {
                    result = Some((|| {
                        let source = crate::patcher::Patcher::open(root)?;
                        ensure!(
                            source.exists(),
                            t(
                                "No Patcher file to import.",
                                "Aucun fichier Patcher à importer."
                            )
                        );
                        let on = source.fullbright()?;
                        patch_module(&mut self.document, "fullbright", on, Value::Null)?;
                        Ok(crate::trf!(
                            "Fullbright is {} in this profile. Save to confirm.",
                            "Clarté {} dans le profil. Enregistre pour confirmer.",
                            if on {
                                t("enabled", "activée")
                            } else {
                                t("disabled", "désactivée")
                            }
                        ))
                    })());
                    ui.close_menu();
                }
                ui.separator();
                ui.strong(t("Duplicate this profile", "Dupliquer ce profil"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_name)
                        .char_limit(48)
                        .hint_text(t("Name for the copy", "Nom de la copie")),
                );
                if ui.button(t("Create a copy", "Créer une copie")).clicked() {
                    result = Some(self.duplicate(root, i));
                    ui.close_menu();
                }
                ui.separator();
                ui.strong(t("Auto-switch", "Changement automatique"));
                if let Some(meta) = self.document.get_mut("profile").filter(|p| p.is_object()) {
                    let mut enabled = meta["autoSwitch"].as_bool().unwrap_or(true);
                    if ui
                        .checkbox(
                            &mut enabled,
                            t(
                                "Enable on specific servers",
                                "Activer sur certains serveurs",
                            ),
                        )
                        .changed()
                    {
                        meta["autoSwitch"] = json!(enabled);
                    }
                    if enabled {
                        ui.label(dim(
                            ui,
                            t(
                                "One server name or address per line",
                                "Un nom ou une adresse par ligne",
                            ),
                        ));
                        let mut servers = meta["serverMatches"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n");
                        if ui
                            .add(egui::TextEdit::multiline(&mut servers).desired_rows(3))
                            .changed()
                        {
                            meta["serverMatches"] = json!(servers.split('\n').collect::<Vec<_>>());
                        }
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(
                    ui,
                    if self.dirty() {
                        t("Save •", "Enregistrer •")
                    } else {
                        t("Save", "Enregistrer")
                    },
                )
                .clicked()
                {
                    result = Some(self.save(root, i).map(|_| {
                        t(
                            "Profile saved for the next launch.",
                            "Profil enregistré pour le prochain lancement.",
                        )
                        .into()
                    }));
                }
            });
        });
        ui.add_space(10.);
        let width = ui.available_width();
        let height = ui.available_height();
        let query = self.query.trim().to_lowercase();
        let found =
            |s: &str| s.to_lowercase().contains(&query) || tr(s).to_lowercase().contains(&query);
        let hits: Vec<_> = CATALOG
            .iter()
            .enumerate()
            .filter(|(_, m)| {
                (self.category == "All" || self.category == m.category)
                    && (query.is_empty()
                        || found(&m.name)
                        || found(&m.id)
                        || m.settings.iter().any(|s| found(&s.label)))
            })
            .collect();
        if hits.is_empty() {
            ui.label(t(
                "No matches found.",
                "Aucun résultat pour cette recherche.",
            ));
            return result;
        }
        if !hits.iter().any(|(idx, _)| *idx == self.selected) {
            self.selected = hits[0].0;
        }
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(egui::vec2(210., height), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("modules").auto_shrink([false, false]).show(ui, |ui| {
                    for (n, m) in hits {
                        let on = self.document["modules"][&m.id]["enabled"].as_bool().unwrap_or(false);
                        let name = RichText::new(tr(&m.name)).color(if on { colors(ui).accent } else { colors(ui).text });
                        if ui.add_sized([194., 30.], egui::SelectableLabel::new(self.selected == n, name)).clicked() {
                            self.selected = n;
                        }
                    }
                });
            });
            let m = &CATALOG[self.selected];
            ui.allocate_ui_with_layout(egui::vec2(width - 222., height), egui::Layout::top_down(egui::Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt(("settings", self.selected)).auto_shrink([false, false]).show(ui, |ui| {
                    card(ui).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let original = self.document["modules"][&m.id].clone();
                        let mut row = if original.is_object() { original.clone() } else { json!({}) };
                        let mut active = row["enabled"].as_bool().unwrap_or_default();
                        let mut key = if row["keybind"].is_object() { row["keybind"].clone() } else { m.keybind.clone() };
                        let key_before = key.clone();
                        let transient = key["mode"].as_u64().unwrap_or(0) != 0;
                        if transient { active = false; }
                        let active_before = active;
                        ui.horizontal_wrapped(|ui| {
                            ui.heading(tr(&m.name));
                            ui.add_enabled(!transient && (!m.unavailable || active),
                                egui::Checkbox::new(&mut active, t("Enabled", "Activé")));
                        });
                        ui.label(dim(ui, tr(&m.description)));
                        if let Some(hint) = m.requirement() {
                            ui.colored_label(if m.unavailable { colors(ui).warn } else { colors(ui).accent }, hint);
                        }
                        if !m.permissions.is_empty() {
                            ui.label(RichText::new(m.permissions.iter().map(|s| tr(s)).collect::<Vec<_>>().join("  ·  ")).small().color(colors(ui).warn));
                        }
                        ui.separator();
                        let compact = ui.available_width() < 480.;
                        if compact {
                            ui.label(t("Keybind", "Raccourci"));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if !compact { ui.label(t("Keybind", "Raccourci")); }
                            bind(ui, &mut key);
                            let mut mode = key["mode"].as_u64().unwrap_or(0).min(2) as usize;
                            let modes = [t("Toggle", "Basculer"), t("Hold", "Maintenir"), t("Once", "Une fois")];
                            egui::ComboBox::from_id_salt("mode").selected_text(modes[mode]).show_ui(ui, |ui| {
                                for (n, label) in modes.iter().enumerate() {
                                    ui.selectable_value(&mut mode, n, *label);
                                }
                            });
                            if key["mode"].as_u64().unwrap_or(0) != mode as u64 {
                                key["mode"] = json!(mode);
                            }
                        });
                        if key["mode"].as_u64().unwrap_or(0) != 0 {
                            ui.label(dim(ui, t("The keybind activates this module temporarily.", "Ce raccourci active le module uniquement pendant son utilisation.")));
                            active = false;
                        }
                        let changed_key = key != key_before;
                        if changed_key {
                            row["keybind"] = key;
                        }
                        if active != active_before || (transient && changed_key && row["enabled"] == true) {
                            row["enabled"] = json!(active);
                        }
                        ui.separator();
                        for s in &m.settings {
                            if m.id=="screen_filters" && s.id=="javaShader" {
                                ui.label(dim(ui,t("Use Java Shaders at the top of the page to adjust imported colors.", "Utilise Shaders Java en haut de la page pour modifier les couleurs importées.")).small());
                                continue;
                            }
                            let mut v = row["settings"].get(&s.id).cloned().unwrap_or_else(|| s.value.clone());
                            if s.value.is_object() && !v.is_object() {
                                v = s.value.clone();
                            }
                            let before = v.clone();
                            ui.push_id(&s.id, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if !query.is_empty() && found(&s.label) {
                                        ui.colored_label(colors(ui).accent, "•");
                                    }
                                    control(ui, s, &mut v);
                                });
                            });
                            if v != before {
                                if !row["settings"].is_object() {
                                    row["settings"] = json!({});
                                }
                                row["settings"][&s.id] = v;
                            }
                        }
                        ui.add_space(10.);
                        if ui.button(t("Reset settings", "Réinitialiser les paramètres")).clicked() {
                            row["settings"] = json!({});
                            row["keybind"] = m.keybind.clone();
                        }
                        if row != original && row.as_object().is_some_and(|o| !o.is_empty()) {
                            self.document["modules"][&m.id] = row;
                        }
                    });
                });
            });
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    #[test]
    fn editor_language_changes_labels_but_preserves_profile_values() {
        let mut french = json!({"modules": {}});
        let mut english = french.clone();
        assert_eq!(tr("Crosshair"), "Viseur");
        assert_eq!(tr("All"), "Tous");
        assert_eq!(key_name(16), "Maj");
        assert_eq!(setups()[1].title, "Plusieurs fenêtres");
        apply_setup(&mut french, 1).unwrap();
        crate::i18n::set_english(true);
        assert_eq!(tr("Crosshair"), "Crosshair");
        assert_eq!(tr("All"), "All");
        assert_eq!(key_name(16), "Shift");
        assert_eq!(setups()[1].title, "Multi-window");
        apply_setup(&mut english, 1).unwrap();
        assert_eq!(french, english);
        crate::i18n::set_english(false);
    }

    #[test]
    fn java_preset_preserves_custom_duration_and_is_atomic() {
        let mut doc = json!({"modules":{"crosshair":{"settings":{"attackDuration":0.4}}}});
        java_motion(&mut doc).unwrap();
        assert_eq!(
            doc["modules"]["crosshair"]["settings"]["attackDuration"],
            0.4
        );
        for id in ["crosshair", "java_dynamic_fov"] {
            let schema = CATALOG.iter().find(|row| row.id == id).unwrap();
            assert_eq!(doc["modules"][id]["enabled"], true);
            for key in doc["modules"][id]["settings"].as_object().unwrap().keys() {
                assert!(schema.settings.iter().any(|s| &s.id == key), "{id}.{key}");
            }
        }
        let mut blocked = json!({"modules":{"java_dynamic_fov":{"keybind":{"mode":1}}}});
        let original = blocked.clone();
        assert!(java_motion(&mut blocked).is_err());
        assert_eq!(blocked, original);
    }

    #[test]
    fn quick_setups_are_reversible_partial_and_match_the_client_schema() {
        for setup in setups() {
            let mut profile = json!({"modules":{"frame_limiter":{"settings":{"showTarget":true}}, "clock":{"enabled":true}}});
            setup.apply(&mut profile).unwrap();
            assert_eq!(profile["modules"]["clock"]["enabled"], true);
            let cap = &profile["modules"]["frame_limiter"];
            assert_eq!(cap["settings"]["unfocusedLimit"], setup.background);
            assert_eq!(cap["settings"]["showTarget"], true);
            for (id, m) in profile["modules"].as_object().unwrap() {
                let schema = CATALOG.iter().find(|row| &row.id == id).unwrap();
                for (key, value) in m["settings"].as_object().into_iter().flatten() {
                    let s = schema.settings.iter().find(|s| &s.id == key).unwrap();
                    if let Some(n) = value.as_f64() {
                        assert!((s.min..=s.max).contains(&n));
                    }
                    if let Some(v) = value.as_str() {
                        assert!(s.options.iter().any(|o| o == v));
                    }
                    assert_eq!(value.is_boolean(), s.value.is_boolean());
                }
            }
            profile["modules"]["battery_mode"]["keybind"]["mode"] = json!(1);
            let old = profile.clone();
            assert!(setups()[0].apply(&mut profile).is_err());
            assert_eq!(old, profile);
        }
        for (id, _, _) in quick() {
            assert!(
                CATALOG
                    .iter()
                    .any(|m| m.id == id && m.keybind["mode"] == 0 && !m.unavailable)
            );
        }
    }
    #[test]
    fn catalog_has_every_starter_and_unique_settings() {
        assert_eq!(CATALOG.len(), 70);
        for starter in STARTERS.as_object().unwrap().values() {
            for name in starter["modules"].as_object().unwrap().keys() {
                assert!(CATALOG.iter().any(|m| m.id == *name), "{name}");
            }
        }
        for m in CATALOG.iter() {
            let mut ids = std::collections::HashSet::new();
            for s in &m.settings {
                assert!(ids.insert(&s.id));
                assert!(!s.value.is_null());
            }
        }
    }
    #[test]
    fn duplicate_preserves_edits_without_overwriting_profiles_or_server_rules() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let i = Instance::new("one".into(), "One".into(), "1".into(), Kind::Gdk);
        let mut e = Editor::open(root, &i, "Global").unwrap();
        e.document["modules"]["fps"]["enabled"] = json!(false);
        for bad in ["global", "..", "aux", "CON", "COM1", "test/folder", ""] {
            e.new_name = bad.into();
            assert!(e.duplicate(root, &i).is_err());
        }
        e.new_name = "Créatif".into();
        e.duplicate(root, &i).unwrap();
        assert!(!e.dirty());
        let copy = Editor::open(root, &i, "Créatif").unwrap();
        assert_eq!(copy.document["modules"]["fps"]["enabled"], false);
        assert_eq!(copy.document["profile"]["isDefault"], false);
        assert_eq!(copy.document["profile"]["autoSwitch"], false);
        assert_eq!(
            Editor::open(root, &i, "Global").unwrap().document["modules"]["fps"]["enabled"],
            true
        );
    }

    #[test]
    fn profile_optimistic_lock_and_backup() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let i = Instance::new("one".into(), "One".into(), "1".into(), Kind::Gdk);
        let mut e = Editor::open(root, &i, "Global").unwrap();
        assert!(!e.dirty());
        e.document["modules"]["fps"]["enabled"] = json!(false);
        assert!(e.dirty());
        e.discard();
        assert!(!e.dirty());
        e.save(root, &i).unwrap();
        e.document["modules"]["fps"]["enabled"] = json!(false);
        e.save(root, &i).unwrap();
        assert!(
            e.file
                .with_file_name("profile.before-launcher.json")
                .exists()
        );
        write(&e.file, b"{}").unwrap();
        assert!(e.save(root, &i).is_err());
    }
}
