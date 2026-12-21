//! Java colour import. Nothing is unpacked or passed to a driver.
use crate::i18n::t;
use crate::{files, glsl, style::*};
use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{self, Color32, Ui};
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use velyx_client_core::shader::{IDENTITY, JavaShader, MAX_PASSES, POINTS, grid};
use zip::ZipArchive;

const SOLEIL: &str = include_str!("../../../packs/soleil/shaders/final.fsh");
const SOURCE_LIMIT: u64 = 64 * 1024;
const ZIP_LIMIT: u64 = 8 * 1024 * 1024;

fn source(reader: impl Read) -> Result<String> {
    let mut text = String::new();
    reader
        .take(SOURCE_LIMIT + 1)
        .read_to_string(&mut text)
        .context(t(
            "Couldn’t read the GLSL fragment shader. Save it as UTF-8 text.",
            "Fragment GLSL illisible. Utilise du texte UTF-8.",
        ))?;
    ensure!(
        text.len() <= SOURCE_LIMIT as usize,
        t(
            "The fragment shader exceeds 64 KiB.",
            "Le fragment dépasse 64 Kio."
        )
    );
    Ok(text)
}

// Read only the virtual shader directory. No files are extracted or compiled
// by the driver. Includes are limited to sibling files in this archive.
fn archive(data: impl AsRef<[u8]>) -> Result<Vec<(String, String)>> {
    read_passes(data.as_ref(), false)
}

fn read_passes(data: &[u8], final_only: bool) -> Result<Vec<(String, String)>> {
    use std::collections::BTreeMap;
    ensure!(
        data.len() <= ZIP_LIMIT as usize,
        t("The archive is too large.", "Archive trop volumineuse.")
    );
    let mut zip = ZipArchive::new(Cursor::new(data)).context(t(
        "Couldn’t read the ZIP archive.",
        "Archive ZIP illisible.",
    ))?;
    ensure!(
        zip.len() <= 256,
        t(
            "This archive contains too many files. Select final.fsh directly.",
            "Archive trop complexe. Choisis directement le fichier final.fsh."
        )
    );
    let mut entries = BTreeMap::new();
    let mut stages = BTreeMap::new();
    let mut root = None;
    let mut vertices = Vec::new();
    for n in 0..zip.len() {
        let file = zip.by_index_raw(n)?;
        let name = file.name().replace('\\', "/").to_ascii_lowercase();
        ensure!(
            file.enclosed_name().is_some()
                && !file.is_symlink()
                && !name.starts_with('/')
                && !name.contains(':')
                && !name.split('/').any(|part| matches!(part, ".." | ".")),
            t(
                "Unsupported file path.",
                "Chemin de fichier non pris en charge."
            )
        );
        if file.is_dir() {
            continue;
        }
        drop(file);
        ensure!(
            entries.insert(name.clone(), n).is_none(),
            t(
                "The pack contains a duplicate file.",
                "Fichier en double dans le pack."
            )
        );
        let (dir, base) = name.rsplit_once('/').unwrap_or(("", name.as_str()));
        // Partial import is an explicit user choice. Never use a dimension
        // override or a second archive root as the default final fragment.
        if final_only
            && (base != "final.fsh"
                || !(dir.is_empty() || dir == "shaders" || dir.ends_with("/shaders")))
        {
            continue;
        }
        if base == "shaders.properties" {
            let config = source(zip.by_index(n)?)?;
            ensure!(
                !config
                    .lines()
                    .map(str::trim)
                    .any(|l| l.starts_with("program.")
                        || l.starts_with("flip.")
                        || l.starts_with("scale.")
                        || l.starts_with("bufferObject.")),
                t(
                    "This pack changes the order or size of the passes.",
                    "Ce pack modifie l’ordre ou la taille des passes."
                )
            );
            continue;
        }
        let Some((id, ext)) = base.rsplit_once('.') else {
            continue;
        };
        if !matches!(ext, "fsh" | "vsh" | "csh" | "gsh" | "tcs" | "tes") {
            continue;
        }
        ensure!(
            dir.is_empty() || dir == "shaders" || dir.ends_with("/shaders"),
            t(
                "Dimension-specific variants and passes in separate folders are not supported.",
                "Les variantes par dimension et les passes dans plusieurs dossiers sont incompatibles."
            )
        );
        if let Some(selected) = root.as_deref() {
            ensure!(
                dir == selected,
                t(
                    "The pack contains multiple shader folders.",
                    "Plusieurs dossiers de shaders dans le pack."
                )
            );
        } else {
            root = Some(dir.to_owned());
        }
        let order = match id {
            "final" => 100,
            "composite" => 0,
            _ => id
                .strip_prefix("composite")
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|&i| (1..=99).contains(&i) && id == format!("composite{i}"))
                .with_context(|| {
                    crate::trf!(
                        "Unsupported pass {base}. Only composite and final color passes can be imported.",
                        "Passe {base} incompatible. Seules les couleurs composite et final peuvent être importées."
                    )
                })?,
        };
        match ext {
            "fsh" => {
                ensure!(
                    stages.insert(order, (n, base.to_owned())).is_none(),
                    t("Duplicate pass.", "Passe en double.")
                );
            }
            "vsh" => vertices.push(order),
            _ => bail!(t(
                "This pass uses a geometry or compute shader.",
                "Cette passe utilise un programme de géométrie ou de calcul."
            )),
        }
    }
    ensure!(
        !stages.is_empty() && stages.len() <= MAX_PASSES as usize,
        t(
            "Choose a pack with one to eight color passes.",
            "Choisis un pack contenant une à huit passes de couleur."
        )
    );
    ensure!(
        vertices.iter().all(|i| stages.contains_key(i)),
        t(
            "A vertex shader has no matching fragment shader.",
            "Programme de sommets sans fragment associé."
        )
    );
    let folder = root.unwrap_or_default();
    let prefix = if folder.is_empty() {
        String::new()
    } else {
        format!("{folder}/")
    };
    let mut result = Vec::new();
    let mut remaining = 32;
    for (n, name) in stages.into_values() {
        let text = source(zip.by_index(n)?)?;
        let mut expanded = String::new();
        for line in text.lines() {
            if let Some(tail) = line.trim().strip_prefix("#include") {
                ensure!(
                    remaining > 0,
                    t("Too many included files.", "Trop de fichiers inclus.")
                );
                remaining -= 1;
                let path = tail
                    .split("//")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .context(t("Invalid GLSL include.", "Inclusion GLSL invalide."))?;
                let rel = path.strip_prefix('/').unwrap_or(path).to_ascii_lowercase();
                ensure!(
                    rel.ends_with(".glsl")
                        && rel
                            .split('/')
                            .all(|c| !c.is_empty() && c != "." && c != "..")
                        && !rel.contains(['\\', ':', '"']),
                    t(
                        "Only .glsl files in the pack can be included.",
                        "Seuls les fichiers .glsl du pack sont acceptés."
                    )
                );
                let pos = entries.get(&format!("{prefix}{rel}")).context(t(
                    "The pack is missing a .glsl file.",
                    "Fichier .glsl absent du pack.",
                ))?;
                let contents = source(zip.by_index(*pos)?)?;
                ensure!(
                    !contents.contains("#include"),
                    t(
                        "Nested includes are not supported.",
                        "Les inclusions imbriquées sont incompatibles."
                    )
                );
                expanded.push_str(&contents);
            } else {
                expanded.push_str(line);
            }
            expanded.push('\n');
            ensure!(
                expanded.len() <= SOURCE_LIMIT as usize,
                t("A pass exceeds 64 KiB.", "Une passe dépasse 64 Kio.")
            );
        }
        result.push((name, expanded));
    }
    Ok(result)
}

fn parse(name: &str, src: &str) -> Result<JavaShader> {
    bake(name, &[("final.fsh".to_string(), src.to_string())])
}

fn aurore() -> Result<JavaShader> {
    bake(
        "Aurore",
        &[
            (
                "composite.fsh".into(),
                include_str!("../../../packs/aurore/shaders/composite.fsh").into(),
            ),
            (
                "final.fsh".into(),
                include_str!("../../../packs/aurore/shaders/final.fsh").into(),
            ),
        ],
    )
}

fn bake(name: &str, stages: &[(String, String)]) -> Result<JavaShader> {
    use std::fmt::Write;
    let name: String = name.chars().filter(|c| !c.is_control()).take(32).collect();
    ensure!(
        !name.trim().is_empty(),
        t("Enter a shader name.", "Nom de shader vide.")
    );
    ensure!(
        (1..=MAX_PASSES as usize).contains(&stages.len()),
        t("Invalid pass count.", "Nombre de passes invalide.")
    );
    let programs = stages
        .iter()
        .map(|(stage, src)| {
            glsl::compile(src).with_context(|| {
                crate::trf!("Unsupported pass {stage}", "Passe {stage} incompatible")
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let mut shader = JavaShader {
        name,
        matrix: IDENTITY,
        intensity: 100,
        passes: programs.len() as u8,
        lut: String::new(),
    };
    if programs.len() == 1
        && let Some(matrix) = programs[0].affine()
    {
        shader.matrix = matrix;
    } else {
        // A single colour cube includes intermediate framebuffer clamps and all
        // nonlinear operations. No GLSL parsing or CPU pixel work during play.
        shader.lut.reserve_exact(POINTS * 6);
        for i in 0..POINTS {
            let mut rgb = grid(i);
            for (p, (label, _)) in programs.iter().zip(stages) {
                rgb = p
                    .eval(rgb)
                    .with_context(|| {
                        crate::trf!("Invalid value in {label}", "Valeur incorrecte dans {label}")
                    })?
                    .map(|v| v.clamp(0., 1.));
            }
            for channel in rgb {
                write!(&mut shader.lut, "{:02x}", (channel * 255.).round() as u8)?;
            }
        }
    }
    Ok(shader)
}

enum Import {
    Complete(JavaShader),
    FinalOnly(JavaShader, anyhow::Error),
}

fn inspect_pack(name: &str, data: &[u8]) -> Result<Import> {
    match archive(data).and_then(|stages| bake(name, &stages)) {
        Ok(shader) => Ok(Import::Complete(shader)),
        Err(reason) => {
            let partial = read_passes(data, true)
                .and_then(|stages| bake(&format!("Final · {name}"), &stages));
            match partial {
                Ok(shader) => Ok(Import::FinalOnly(shader, reason)),
                Err(_) => Err(reason),
            }
        }
    }
}

fn import(path: &Path) -> Result<Import> {
    let meta = files::regular(path)?;
    ensure!(
        meta.is_file(),
        t(
            "Select a .fsh shader or a .zip archive.",
            "Sélectionne un shader .fsh ou une archive .zip."
        )
    );
    let file = std::fs::File::open(path)?;
    let ext = path
        .extension()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Java");
    match ext.as_str() {
        "zip" => {
            ensure!(
                meta.len() <= ZIP_LIMIT,
                t(
                    "The pack exceeds 8 MiB. Choose a .fsh file.",
                    "Le pack dépasse 8 Mio. Choisis un fragment .fsh."
                )
            );
            let mut data = Vec::new();
            file.take(ZIP_LIMIT + 1).read_to_end(&mut data)?;
            inspect_pack(name, &data)
        }
        "fsh" | "glsl" => parse(name, &source(file)?).map(Import::Complete),
        _ => bail!(t(
            "Choose a .fsh, .glsl, or .zip file.",
            "Choisis un fichier .fsh, .glsl ou .zip."
        )),
    }
}

#[cfg(windows)]
fn choose() -> Result<Option<PathBuf>> {
    crate::platform::choose_file(true)
}
#[cfg(not(windows))]
fn choose() -> Result<Option<PathBuf>> {
    bail!(t(
        "The file picker is available on Windows. You can also drop a file on the Modules page.",
        "Sélecteur disponible sous Windows. Tu peux aussi déposer un fichier dans Modules."
    ))
}

fn apply(doc: &mut Value, shader: Option<&JavaShader>) -> Result<String> {
    let mut next = doc.clone();
    if let Some(shader) = shader {
        let encoded = serde_json::to_string(&shader)?;
        ensure!(
            JavaShader::from_json(&encoded).is_some(),
            t("Invalid color matrix.", "Matrice de couleur invalide.")
        );
        crate::editor::patch_module(
            &mut next,
            "screen_filters",
            true,
            json!({"javaShader":encoded}),
        )?;
    } else {
        ensure!(
            next["modules"]["screen_filters"]["settings"].is_object(),
            t(
                "The filter settings are damaged.",
                "Réglages de filtres endommagés."
            )
        );
        next["modules"]["screen_filters"]["settings"]["javaShader"] = json!("");
    }
    *doc = next;
    Ok(t(
        "Save your profile to apply these colors next time you play.",
        "Enregistre le profil pour appliquer les couleurs à la prochaine partie.",
    )
    .into())
}

#[derive(Default)]
pub struct Picker {
    pending: Option<std::sync::mpsc::Receiver<Result<Import>>>,
    proposed: Option<JavaShader>,
    decoded: Option<(String, JavaShader)>,
    images: Option<(egui::TextureHandle, egui::TextureHandle)>,
    dark: bool,
}

impl Picker {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    fn start(&mut self, ui: &Ui, file: Option<PathBuf>) -> Result<String> {
        ensure!(!self.busy(), t("Import in progress.", "Import en cours."));
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let ctx = ui.ctx().clone();
        std::thread::Builder::new()
            .name("shader-import".into())
            .spawn(move || {
                let result = match file {
                    Some(path) => import(&path),
                    None => aurore().map(Import::Complete),
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            })?;
        self.proposed = None;
        self.pending = Some(rx);
        Ok(t("Preparing colors…", "Préparation des couleurs…").into())
    }

    pub fn poll(&mut self, doc: &mut Value) -> Option<Result<String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!(t(
                "Import interrupted.",
                "Import interrompu."
            ))),
        };
        self.pending = None;
        Some(result.and_then(|item| match item {
            Import::Complete(shader) => apply(doc, Some(&shader)),
            Import::FinalOnly(shader, reason) => {
                self.proposed = Some(shader);
                let message = t(
                    "Couldn’t import the full pack. Open Java Shaders to import just the final colors.",
                    "Pack incomplet. Dans Shaders Java, tu peux choisir les couleurs finales seules.",
                );
                Err(reason.context(message))
            }
        }))
    }

    fn preview(&mut self, ui: &mut Ui, shader: &JavaShader) {
        let dark = ui.visuals().dark_mode;
        if self.images.is_none() || dark != self.dark {
            let scene = panorama_pixels(dark);
            let mut original = egui::ColorImage::new([110, 44], Color32::BLACK);
            for y in 0..44 {
                for x in 0..110 {
                    original[(x, y)] = scene[(x + 122, y)];
                }
            }
            let mut image = original.clone();
            let sample = shader.preview_sampler();
            for pixel in &mut image.pixels {
                let [r, g, b] = sample([pixel.r(), pixel.g(), pixel.b()]);
                *pixel = Color32::from_rgb(r, g, b);
            }
            let tex = |name: &str, image| {
                ui.ctx()
                    .load_texture(name, image, egui::TextureOptions::NEAREST)
            };
            self.images = Some((tex("original", original), tex("preview", image)));
            self.dark = dark;
        }
        if let Some((before, after)) = &self.images {
            ui.columns(2, |columns| {
                for (col, (label, tex)) in columns.iter_mut().zip([
                    (t("Before", "Avant"), before),
                    (t("After", "Avec le filtre"), after),
                ]) {
                    let width = col.available_width();
                    col.add(
                        egui::Image::new((tex.id(), egui::vec2(width, width * 0.4)))
                            .corner_radius(8),
                    );
                    col.label(dim(col, label).small());
                }
            });
        }
    }

    pub fn show(&mut self, ui: &mut Ui, doc: &mut Value) -> Option<Result<String>> {
        if ui.is_enabled()
            && !self.busy()
            && let Some(path) = ui
                .ctx()
                .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))
        {
            return Some(self.start(ui, Some(path)));
        }
        let mut result = None;
        let partial_hint = t(
            "This pack isn’t fully supported. You can import the colors from final.fsh without the other effects.",
            "Le pack entier est incompatible. Tu peux reprendre les couleurs de final.fsh sans les autres effets.",
        );
        let intro = t(
            "Try a filter or import a Java shader pack. Adjust the intensity before saving.",
            "Essaie un filtre ou importe ton pack Java. Tu pourras régler l’intensité avant d’enregistrer.",
        );
        let formats = t(
            "Drop a ZIP, .fsh, or .glsl file on the Modules page. Up to 8 color passes are supported. Dynamic shadows, reflections, and depth effects are unavailable.",
            "Dépose un ZIP, un .fsh ou un .glsl dans Modules. Jusqu’à 8 passes de couleur. Les ombres dynamiques, les reflets et la profondeur restent incompatibles.",
        );
        // A plain column inside the menu, whose own layout would justify the text.
        ui.menu_button(t("Java Shaders", "Shaders Java"), |ui| {
            ui.vertical(|ui| {
                ui.set_width(384.);
                ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                ui.spacing_mut().interact_size.y = 34.;
                if let Some(shader) = &self.proposed {
                    ui.strong(&shader.name);
                    ui.label(dim(ui, partial_hint));
                    ui.horizontal(|ui| {
                        if ui
                            .button(t("Import final colors only", "Couleurs finales seules"))
                            .clicked()
                        {
                            result = Some(apply(doc, self.proposed.take().as_ref()));
                        }
                        if ui.button(t("Cancel", "Annuler")).clicked() {
                            self.proposed = None;
                            result = Some(Ok(t("Profile unchanged.", "Profil inchangé.").into()));
                        }
                    });
                    ui.separator();
                }
                let row = &doc["modules"]["screen_filters"];
                let encoded = row["settings"]["javaShader"].as_str().unwrap_or_default();
                // The profile can change outside this menu. Compare the stored
                // string before decoding a new 29 KiB table or generating textures.
                let decoded = self
                    .decoded
                    .take()
                    .filter(|(src, _)| src == encoded)
                    .or_else(|| {
                        self.images = None;
                        JavaShader::from_json(encoded).map(|shader| (encoded.to_owned(), shader))
                    });
                if let Some((source, mut shader)) = decoded {
                    ui.horizontal(|ui| {
                        ui.strong(&shader.name);
                        let details = if shader.passes > 1 {
                            crate::trf!("{} passes combined", "{} passes regroupées", shader.passes)
                        } else if !shader.lut.is_empty() {
                            t("Color curve", "Courbe de couleur").into()
                        } else {
                            t("Colors", "Couleurs").into()
                        };
                        ui.label(dim(ui, details).small());
                    });
                    if row["enabled"] != true {
                        ui.label(t(
                            "Screen filters are off.",
                            "Le module Filtres d’écran est désactivé.",
                        ));
                    }
                    ui.spacing_mut().slider_width = 192.;
                    let changed = ui
                        .add(
                            egui::Slider::new(&mut shader.intensity, 0..=100)
                                .suffix(t("%", " %"))
                                .text(t("Intensity", "Intensité")),
                        )
                        .changed();
                    let mut source = source;
                    if changed {
                        let update = apply(doc, Some(&shader));
                        if update.is_ok() {
                            source = doc["modules"]["screen_filters"]["settings"]["javaShader"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned();
                        } else {
                            result = Some(update);
                            return;
                        }
                        result = Some(update);
                        self.images = None;
                    }
                    self.preview(ui, &shader);
                    self.decoded = Some((source, shader));
                } else {
                    ui.strong(t("Original colors", "Couleurs du jeu"));
                    ui.label(dim(ui, intro));
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button("Soleil")
                        .on_hover_text(t("Warm tones", "Teintes chaudes"))
                        .clicked()
                    {
                        self.proposed = None;
                        result = Some(parse("Soleil", SOLEIL).and_then(|s| apply(doc, Some(&s))));
                    }
                    if ui
                        .button("Aurore")
                        .on_hover_text(t(
                            "Cool blue shadows and peach highlights",
                            "Ombres bleutées et lumière pêche",
                        ))
                        .clicked()
                    {
                        result = Some(self.start(ui, None));
                    }
                    if ui.button(t("Import…", "Importer…")).clicked() {
                        match choose() {
                            Ok(Some(file)) => result = Some(self.start(ui, Some(file))),
                            Ok(None) => {}
                            Err(e) => result = Some(Err(e)),
                        }
                    }
                    if doc["modules"]["screen_filters"]["settings"]["javaShader"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty())
                        && ui.button(t("Remove", "Retirer")).clicked()
                    {
                        result = Some(apply(doc, None));
                    }
                });
                ui.label(dim(ui, formats).small());
            })
        });
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn pack(extra: &[(&str, &str)]) -> Result<Vec<u8>> {
        let files = [
            ("shaders/final.fsh", SOLEIL),
            (
                "shaders/final.vsh",
                include_str!("../../../packs/soleil/shaders/final.vsh"),
            ),
        ];
        zip_files(&[files.as_slice(), extra].concat())
    }
    fn zip_files(files: &[(&str, &str)]) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for &(name, content) in files {
            zip.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )?;
            zip.write_all(content.as_bytes())?;
        }
        Ok(zip.finish()?.into_inner())
    }
    #[test]
    fn changing_language_keeps_shader_data_and_localizes_errors() -> Result<()> {
        let before = crate::i18n::english();
        let original = parse("Soleil", SOLEIL)?;
        for english in [false, true] {
            crate::i18n::set_english(english);
            let shader = parse("Soleil", SOLEIL)?;
            assert_eq!(shader, original);
            let mut profile = json!({"modules":{}});
            let prompt = apply(&mut profile, Some(&shader))?;
            assert!(prompt.starts_with(if english {
                "Save your profile"
            } else {
                "Enregistre le profil"
            }));
            let error = parse("Soleil", "void main(){}").unwrap_err();
            assert_eq!(
                error.to_string(),
                if english {
                    "Unsupported pass final.fsh"
                } else {
                    "Passe final.fsh incompatible"
                }
            );
            assert_eq!(
                error.root_cause().to_string(),
                if english {
                    "This shader does not sample the game color."
                } else {
                    "Aucune lecture de la couleur du jeu."
                }
            );
        }
        crate::i18n::set_english(before);
        Ok(())
    }

    #[test]
    fn original_java_pack_roundtrips_and_matches_the_native_profile() -> Result<()> {
        let bytes = pack(&[])?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Soleil.zip");
        std::fs::write(&path, &bytes)?;
        let Import::Complete(effect) = import(&path)? else {
            panic!("incomplete Soleil")
        };
        assert_eq!(effect, parse("Soleil", SOLEIL)?);
        assert!(effect.matrix[0] > effect.matrix[10]);
        let mut doc = json!({"modules":{"screen_filters":{"settings":{"nightShift":0.1}}}});
        apply(&mut doc, Some(&effect))?;
        let filters = &doc["modules"]["screen_filters"];
        assert_eq!(filters["enabled"], true);
        assert_eq!(
            JavaShader::from_json(filters["settings"]["javaShader"].as_str().unwrap()),
            Some(effect)
        );
        apply(&mut doc, None)?;
        assert_eq!(
            doc["modules"]["screen_filters"]["settings"]["nightShift"],
            0.1
        );
        Ok(())
    }
    #[test]
    fn bounded_zip_read_rejects_unsupported_passes_indirection_and_oversize() -> Result<()> {
        assert!(archive(pack(&[("shaders/shadow.fsh", "")])?).is_err());
        assert!(archive(pack(&[("../outside", "")])?).is_err());
        assert!(archive(pack(&[("other/shaders/final.fsh", "")])?).is_err());
        assert!(archive(vec![0; 64]).is_err());
        assert!(source(&vec![b'a'; 65537][..]).is_err());
        Ok(())
    }

    #[test]
    fn aurore_zip_matches_built_in_and_profile() -> Result<()> {
        let bytes = zip_files(&[
            (
                "shaders/final.vsh",
                include_str!("../../../packs/aurore/shaders/final.vsh"),
            ),
            (
                "shaders/final.fsh",
                include_str!("../../../packs/aurore/shaders/final.fsh"),
            ),
            (
                "shaders/composite.vsh",
                include_str!("../../../packs/aurore/shaders/composite.vsh"),
            ),
            (
                "shaders/composite.fsh",
                include_str!("../../../packs/aurore/shaders/composite.fsh"),
            ),
        ])?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Aurore.zip");
        std::fs::write(&path, &bytes)?;
        let Import::Complete(shader) = import(&path)? else {
            panic!("incomplete Aurore")
        };
        assert_eq!(shader, aurore()?);
        assert_eq!(shader.passes, 2);
        assert_eq!(shader.lut.len(), POINTS * 6);
        assert_eq!(shader.preview([0, 0, 0]), [3, 2, 6]);
        assert_eq!(shader.preview([255, 255, 255]), [255, 244, 234]);
        let mut doc = json!({"modules":{}});
        apply(&mut doc, Some(&shader))?;
        let value = doc["modules"]["screen_filters"]["settings"]["javaShader"]
            .as_str()
            .unwrap();
        assert_eq!(JavaShader::from_json(value), Some(shader));
        Ok(())
    }

    #[test]
    fn numeric_order_framebuffer_clamp_and_local_includes() -> Result<()> {
        let first = "#version 120\n#include \"/lib/offset.glsl\"\nuniform sampler2D colortex0; varying vec2 uv; void main(){gl_FragColor=texture2D(colortex0,uv)+vec4(lift,lift,lift,0.);}";
        let second = "uniform sampler2D colortex0; varying vec2 uv; void main(){gl_FragColor=texture2D(colortex0,uv)*vec4(0.5,0.5,0.5,1.);}";
        let stages = archive(zip_files(&[
            ("folder/shaders/composite10.fsh", second),
            ("folder/shaders/lib/offset.glsl", "const float lift=0.5;"),
            ("folder/shaders/composite2.fsh", first),
        ])?)?;
        let shader = bake("Test", &stages)?;
        assert_eq!(shader.preview([0, 255, 0]), [64, 128, 64]);
        for bad in ["../other.glsl", "/lib/offset.glsl", "file:///etc/test.glsl"] {
            let code = first.replace("/lib/offset.glsl", bad);
            assert!(archive(zip_files(&[("shaders/composite.fsh", &code)])?).is_err());
        }
        assert!(
            archive(zip_files(&[
                ("shaders/composite.fsh", first),
                ("shaders/lib/offset.glsl", "#include \"/lib/offset.glsl\"")
            ])?)
            .is_err()
        );
        assert!(bake("Test", &vec![("stage".into(), second.into()); 9]).is_err());
        Ok(())
    }

    #[test]
    fn complex_packs_require_confirmation_and_leave_the_profile_intact() -> Result<()> {
        let data = pack(&[
            ("shaders/gbuffers_terrain.fsh", "unsupported"),
            ("shaders/shadow.fsh", "unsupported"),
        ])?;
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(inspect_pack("Skies", &data)).unwrap();
        let mut picker = Picker {
            pending: Some(rx),
            ..Default::default()
        };
        let mut doc = json!({"modules":{"fps":{"enabled":true}}});
        let before = doc.clone();
        assert!(picker.poll(&mut doc).unwrap().is_err());
        assert_eq!(doc, before);
        let shader = picker.proposed.take().unwrap();
        assert_eq!(shader.name, "Final · Skies");
        apply(&mut doc, Some(&shader))?;
        assert_eq!(doc["modules"]["screen_filters"]["enabled"], true);
        assert!(inspect_pack("Skies", &pack(&[("more/shaders/final.fsh", SOLEIL)])?).is_err());
        assert!(inspect_pack("Skies", &pack(&[("../outside", "")])?).is_err());
        Ok(())
    }
}
