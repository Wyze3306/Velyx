//! Java colour import. Nothing is unpacked or passed to a driver.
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
        .context("Fragment GLSL illisible. Utilise du texte UTF-8.")?;
    ensure!(
        text.len() <= SOURCE_LIMIT as usize,
        "Le fragment dépasse 64 Kio."
    );
    Ok(text)
}

// Read only the virtual shader directory. No files are extracted or compiled
// by the driver. Includes are limited to sibling files in this archive.
fn archive(data: Vec<u8>) -> Result<Vec<(String, String)>> {
    use std::collections::BTreeMap;
    ensure!(
        data.len() <= ZIP_LIMIT as usize,
        "Archive trop volumineuse."
    );
    let mut zip = ZipArchive::new(Cursor::new(data)).context("Archive ZIP illisible.")?;
    ensure!(
        zip.len() <= 256,
        "Archive trop complexe. Choisis directement le fichier final.fsh."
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
            "Chemin de fichier non pris en charge."
        );
        if file.is_dir() {
            continue;
        }
        drop(file);
        ensure!(
            entries.insert(name.clone(), n).is_none(),
            "Fichier en double dans le pack."
        );
        let (dir, base) = name.rsplit_once('/').unwrap_or(("", name.as_str()));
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
                "Ce pack modifie l’ordre ou la taille des passes."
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
            "Les variantes par dimension et les passes dans plusieurs dossiers sont incompatibles."
        );
        if let Some(selected) = root.as_deref() {
            ensure!(
                dir == selected,
                "Plusieurs dossiers de shaders dans le pack."
            );
        } else {
            root = Some(dir.to_owned());
        }
        let order=match id {
            "final"=>100,
            "composite"=>0,
            _=>id.strip_prefix("composite").and_then(|s|s.parse::<u8>().ok())
                .filter(|&i|(1..=99).contains(&i) && id==format!("composite{i}"))
                .with_context(||format!("Passe {base} incompatible. Seules les couleurs composite et final peuvent être importées."))?,
        };
        match ext {
            "fsh" => {
                ensure!(
                    stages.insert(order, (n, base.to_owned())).is_none(),
                    "Passe en double."
                );
            }
            "vsh" => vertices.push(order),
            _ => bail!("Cette passe utilise un programme de géométrie ou de calcul."),
        }
    }
    ensure!(
        !stages.is_empty() && stages.len() <= MAX_PASSES as usize,
        "Choisis un pack contenant une à huit passes de couleur."
    );
    ensure!(
        vertices.iter().all(|i| stages.contains_key(i)),
        "Programme de sommets sans fragment associé."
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
                ensure!(remaining > 0, "Trop de fichiers inclus.");
                remaining -= 1;
                let path = tail
                    .split("//")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.strip_suffix('"'))
                    .context("Inclusion GLSL invalide.")?;
                let rel = path.strip_prefix('/').unwrap_or(path).to_ascii_lowercase();
                ensure!(
                    rel.ends_with(".glsl")
                        && rel
                            .split('/')
                            .all(|c| !c.is_empty() && c != "." && c != "..")
                        && !rel.contains(['\\', ':', '"']),
                    "Seuls les fichiers .glsl du pack sont acceptés."
                );
                let pos = entries
                    .get(&format!("{prefix}{rel}"))
                    .context("Fichier .glsl absent du pack.")?;
                let contents = source(zip.by_index(*pos)?)?;
                ensure!(
                    !contents.contains("#include"),
                    "Les inclusions imbriquées sont incompatibles."
                );
                expanded.push_str(&contents);
            } else {
                expanded.push_str(line);
            }
            expanded.push('\n');
            ensure!(
                expanded.len() <= SOURCE_LIMIT as usize,
                "Une passe dépasse 64 Kio."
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
    ensure!(!name.trim().is_empty(), "Nom de shader vide.");
    ensure!(
        (1..=MAX_PASSES as usize).contains(&stages.len()),
        "Nombre de passes invalide."
    );
    let programs = stages
        .iter()
        .map(|(stage, src)| {
            glsl::compile(src).with_context(|| format!("Passe {stage} incompatible"))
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
                    .with_context(|| format!("Valeur incorrecte dans {label}"))?
                    .map(|v| v.clamp(0., 1.));
            }
            for channel in rgb {
                write!(&mut shader.lut, "{:02x}", (channel * 255.).round() as u8)?;
            }
        }
    }
    Ok(shader)
}

fn import(path: &Path) -> Result<JavaShader> {
    let meta = files::regular(path)?;
    ensure!(
        meta.is_file(),
        "Sélectionne un shader .fsh ou une archive .zip."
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
                "Le pack dépasse 8 Mio. Choisis un fragment .fsh."
            );
            let mut data = Vec::new();
            file.take(ZIP_LIMIT + 1).read_to_end(&mut data)?;
            bake(name, &archive(data)?)
        }
        "fsh" | "glsl" => parse(name, &source(file)?),
        _ => bail!("Choisis un fichier .fsh, .glsl ou .zip."),
    }
}

#[cfg(windows)]
fn choose() -> Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buf = vec![0u16; 32768];
    let filters: Vec<u16> = "Shader Java (*.fsh, *.glsl, *.zip)\0*.fsh;*.glsl;*.zip\0\0"
        .encode_utf16()
        .collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFilter: filters.as_ptr(),
        lpstrTitle: windows_sys::w!("Choisir un shader Java"),
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let code = unsafe { CommDlgExtendedError() };
        ensure!(
            code == 0,
            "Impossible d’ouvrir le sélecteur Windows ({code})."
        );
        return Ok(None);
    }
    let size = buf
        .iter()
        .position(|&x| x == 0)
        .context("Chemin trop long")?;
    Ok(Some(OsString::from_wide(&buf[..size]).into()))
}
#[cfg(not(windows))]
fn choose() -> Result<Option<PathBuf>> {
    bail!("Sélecteur disponible sous Windows. Tu peux aussi déposer un fichier dans Modules.")
}

pub fn apply(doc: &mut Value, shader: Option<JavaShader>) -> Result<String> {
    let mut next = doc.clone();
    if let Some(shader) = shader {
        let encoded = serde_json::to_string(&shader)?;
        ensure!(
            JavaShader::from_json(&encoded).is_some(),
            "Matrice de couleur invalide."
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
            "Réglages de filtres endommagés."
        );
        next["modules"]["screen_filters"]["settings"]["javaShader"] = json!("");
    }
    *doc = next;
    Ok("Enregistre le profil pour appliquer les couleurs à la prochaine partie.".into())
}

#[derive(Default)]
pub struct Picker {
    pending: Option<std::sync::mpsc::Receiver<Result<JavaShader>>>,
    cached: Option<JavaShader>,
    images: Option<(egui::TextureHandle, egui::TextureHandle)>,
    dark: bool,
}

impl Picker {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    fn start(&mut self, ui: &Ui, file: Option<PathBuf>) -> Result<String> {
        ensure!(!self.busy(), "Import en cours.");
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let ctx = ui.ctx().clone();
        std::thread::Builder::new()
            .name("shader-import".into())
            .spawn(move || {
                let result = match file {
                    Some(path) => import(&path),
                    None => aurore(),
                };
                let _ = tx.send(result);
                ctx.request_repaint();
            })?;
        self.pending = Some(rx);
        Ok("Préparation des couleurs…".into())
    }

    pub fn poll(&mut self, doc: &mut Value) -> Option<Result<String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("Import interrompu.")),
        };
        self.pending = None;
        Some(result.and_then(|s| apply(doc, Some(s))))
    }

    fn preview(&mut self, ui: &mut Ui, shader: &JavaShader) {
        let dark = ui.visuals().dark_mode;
        if self.cached.as_ref() != Some(shader) || dark != self.dark {
            let scene = panorama_pixels(dark);
            let mut original = egui::ColorImage::new([110, 44], Color32::BLACK);
            for y in 0..44 {
                for x in 0..110 {
                    original[(x, y)] = scene[(x + 122, y)];
                }
            }
            let mut image = original.clone();
            for pixel in &mut image.pixels {
                let [r, g, b] = shader.preview([pixel.r(), pixel.g(), pixel.b()]);
                *pixel = Color32::from_rgb(r, g, b);
            }
            let tex = |name: &str, image| {
                ui.ctx()
                    .load_texture(name, image, egui::TextureOptions::NEAREST)
            };
            self.images = Some((tex("original", original), tex("preview", image)));
            self.cached = Some(shader.clone());
            self.dark = dark;
        }
        if let Some((before, after)) = &self.images {
            ui.columns(2, |columns| {
                for (col, (label, tex)) in columns
                    .iter_mut()
                    .zip([("Avant", before), ("Avec le filtre", after)])
                {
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
        ui.menu_button("Shaders Java", |ui| {
            ui.set_width(384.);
            ui.spacing_mut().item_spacing=egui::vec2(8.,8.);
            ui.spacing_mut().interact_size.y=34.;
            let row=&doc["modules"]["screen_filters"];
            let encoded=row["settings"]["javaShader"].as_str().unwrap_or_default();
            if let Some(mut shader)=JavaShader::from_json(encoded) {
                ui.horizontal(|ui|{
                    ui.strong(&shader.name);
                    let details=if shader.passes>1 {format!("{} passes regroupées",shader.passes)}
                        else if !shader.lut.is_empty() {"Courbe de couleur".into()}else{"Couleurs".into()};
                    ui.label(dim(ui,details).small());
                });
                if row["enabled"]!=true{ui.label("Le module Filtres d’écran est désactivé.");}
                ui.spacing_mut().slider_width=192.;
                let changed=ui.add(egui::Slider::new(&mut shader.intensity,0..=100).suffix(" %").text("Intensité")).changed();
                self.preview(ui,&shader);
                if changed { result=Some(apply(doc,Some(shader))); }
            } else {
                ui.strong("Couleurs du jeu");
                ui.label(dim(ui,"Essaie un filtre ou importe ton pack Java. Tu pourras régler l’intensité avant d’enregistrer."));
            }
            ui.separator();
            ui.horizontal_wrapped(|ui|{
                if ui.button("Soleil").on_hover_text("Teintes chaudes").clicked(){
                    result=Some(parse("Soleil",SOLEIL).and_then(|s|apply(doc,Some(s))));
                }
                if ui.button("Aurore").on_hover_text("Ombres bleutées et lumière pêche").clicked(){
                    result=Some(self.start(ui,None));
                }
                if ui.button("Importer…").clicked(){
                    match choose(){
                        Ok(Some(file))=>result=Some(self.start(ui,Some(file))),
                        Ok(None)=>{},
                        Err(e)=>result=Some(Err(e)),
                    }
                }
                if doc["modules"]["screen_filters"]["settings"]["javaShader"].as_str().is_some_and(|s|!s.is_empty()) && ui.button("Retirer").clicked(){
                    result=Some(apply(doc,None));
                }
            });
            ui.label(dim(ui,"Dépose un ZIP, un .fsh ou un .glsl dans Modules. Jusqu’à 8 passes de couleur. Les ombres dynamiques, les reflets et la profondeur restent incompatibles.").small());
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
    fn original_java_pack_roundtrips_and_matches_the_native_profile() -> Result<()> {
        let bytes = pack(&[])?;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Soleil.zip");
        std::fs::write(&path, &bytes)?;
        let effect = import(&path)?;
        assert_eq!(effect, parse("Soleil", SOLEIL)?);
        assert!(effect.matrix[0] > effect.matrix[10]);
        let mut doc = json!({"modules":{"screen_filters":{"settings":{"nightShift":0.1}}}});
        apply(&mut doc, Some(effect.clone()))?;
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
        if let Some(output) = std::env::var_os("VELYX_EXPORT_SHADER") {
            crate::model::write(Path::new(&output), &bytes)?;
        }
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
    fn aurore_release_zip_matches_built_in_and_profile() -> Result<()> {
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
        let shader = import(&path)?;
        assert_eq!(shader, aurore()?);
        assert_eq!(shader.passes, 2);
        assert_eq!(shader.lut.len(), POINTS * 6);
        assert_eq!(shader.preview([0, 0, 0]), [3, 2, 6]);
        assert_eq!(shader.preview([255, 255, 255]), [255, 244, 234]);
        let mut doc = json!({"modules":{}});
        apply(&mut doc, Some(shader.clone()))?;
        let value = doc["modules"]["screen_filters"]["settings"]["javaShader"]
            .as_str()
            .unwrap();
        assert_eq!(JavaShader::from_json(value), Some(shader));
        if let Some(output) = std::env::var_os("VELYX_EXPORT_AURORE") {
            crate::model::write(Path::new(&output), &bytes)?;
        }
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
}
