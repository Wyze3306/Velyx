//! Java single-pass colour import. Nothing is unpacked or passed to a driver.
use crate::{files, glsl, style::*};
use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{self, Color32, Ui};
use serde_json::{Value, json};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use velyx_client_core::shader::JavaShader;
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

fn archive(data: Vec<u8>) -> Result<String> {
    let mut zip = ZipArchive::new(Cursor::new(data)).context("Archive ZIP illisible.")?;
    ensure!(
        zip.len() <= 256,
        "Archive trop complexe. Choisis directement le fichier final.fsh."
    );
    let mut fragment = None;
    for n in 0..zip.len() {
        let file = zip.by_index_raw(n)?;
        ensure!(
            file.enclosed_name().is_some() && !file.is_symlink(),
            "Chemin de fichier non pris en charge."
        );
        let name = file.name().replace('\\', "/").to_ascii_lowercase();
        let base = name.rsplit('/').next().unwrap_or_default();
        if base == "final.fsh"
            && (name == base || name == "shaders/final.fsh" || name.ends_with("/shaders/final.fsh"))
        {
            ensure!(
                fragment.replace(n).is_none(),
                "Plusieurs passes finales. Choisis le fichier .fsh à importer."
            );
        } else if (base.ends_with(".fsh")
            || base.ends_with(".vsh")
            || base.ends_with(".csh")
            || base.ends_with(".gsh"))
            && base != "final.vsh"
        {
            bail!(
                "Ce pack utilise plusieurs passes. Seuls les effets de couleur d’une passe finale sont pris en charge."
            );
        }
    }
    let n = fragment.context("Le ZIP doit contenir shaders/final.fsh.")?;
    let file = zip.by_index(n)?;
    ensure!(file.size() <= SOURCE_LIMIT, "Le fragment dépasse 64 Kio.");
    source(file)
}

fn parse(name: &str, src: &str) -> Result<JavaShader> {
    let matrix = glsl::translate(src).context("Shader incompatible avec le rendu de Bedrock")?;
    let name: String = name.chars().filter(|c| !c.is_control()).take(32).collect();
    ensure!(!name.trim().is_empty(), "Nom de shader vide.");
    Ok(JavaShader {
        name,
        matrix,
        intensity: 100,
    })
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
    let code = match ext.as_str() {
        "zip" => {
            ensure!(
                meta.len() <= ZIP_LIMIT,
                "Le pack dépasse 8 Mio. Choisis le fragment .fsh."
            );
            let mut data = Vec::new();
            file.take(ZIP_LIMIT + 1).read_to_end(&mut data)?;
            ensure!(
                data.len() <= ZIP_LIMIT as usize,
                "Archive trop volumineuse."
            );
            archive(data)?
        }
        "fsh" | "glsl" => source(file)?,
        _ => bail!("Choisis un fichier .fsh, .glsl ou .zip."),
    };
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Java");
    parse(name, &code)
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

pub fn dropped(ui: &Ui, doc: &mut Value) -> Option<Result<String>> {
    let path = ui
        .ctx()
        .input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone()))?;
    Some(import(&path).and_then(|s| apply(doc, Some(s))))
}

pub fn menu(ui: &mut Ui, doc: &mut Value) -> Option<Result<String>> {
    let mut result = None;
    ui.menu_button("Shaders Java",|ui|{
        ui.set_width(340.);
        ui.strong("Couleurs du jeu");
        ui.label(dim(ui,"Importe un fragment .fsh ou un ZIP à une passe. Les ombres, les reflets et les effets de profondeur ne sont pas pris en charge.").small());
        let row=&doc["modules"]["screen_filters"];
        let encoded=row["settings"]["javaShader"].as_str().unwrap_or_default();
        if let Some(mut shader)=JavaShader::from_json(encoded) {
            ui.separator();
            ui.strong(&shader.name);
            if row["enabled"]!=true{ui.label("Le module Filtres d’écran est désactivé.");}
            let changed=ui.add(egui::Slider::new(&mut shader.intensity,0..=100).suffix(" %").text("Intensité")).changed();
            let m=shader.applied();
            ui.horizontal(|ui|{
                ui.spacing_mut().item_spacing.x=2.;
                for rgb in [[30,24,52],[70,90,153],[91,183,161],[158,208,235],[235,137,123],[254,194,129],[248,242,230]]{
                    let channel=|i:usize|{
                        let v=rgb[0] as f32*m[i]+rgb[1] as f32*m[4+i]+rgb[2] as f32*m[8+i]+255.*m[16+i];
                        v.round().clamp(0.,255.) as u8
                    };
                    let (r,_)=ui.allocate_exact_size(egui::vec2(46.,23.),egui::Sense::hover());
                    ui.painter().rect_filled(r,4,Color32::from_rgb(channel(0),channel(1),channel(2)));
                }
            });
            if changed { result=Some(apply(doc,Some(shader))); }
        }
        ui.separator();
        ui.horizontal_wrapped(|ui|{
            if ui.button("Importer…").clicked(){
                match choose(){
                    Ok(Some(file))=>result=Some(import(&file).and_then(|s|apply(doc,Some(s)))),
                    Ok(None)=>{},
                    Err(e)=>result=Some(Err(e)),
                }
                ui.close_menu();
            }
            if ui.button("Essayer Soleil").clicked(){
                result=Some(parse("Soleil",SOLEIL).and_then(|s|apply(doc,Some(s))));
            }
            if doc["modules"]["screen_filters"]["settings"]["javaShader"].as_str().is_some_and(|s|!s.is_empty()) && ui.button("Retirer").clicked(){
                result=Some(apply(doc,None));
            }
        });
        ui.label(dim(ui,"Les couleurs sont enregistrées avec le profil. Tu peux aussi déposer un fichier sur la page Modules.").small());
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn pack(extra: &[(&str, &str)]) -> Result<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let files = [
            ("shaders/final.fsh", SOLEIL),
            (
                "shaders/final.vsh",
                include_str!("../../../packs/soleil/shaders/final.vsh"),
            ),
        ];
        for &(name, content) in files.iter().chain(extra.iter()) {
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
    fn bounded_zip_read_rejects_multipass_indirection_and_oversize() -> Result<()> {
        assert!(archive(pack(&[("shaders/composite.fsh", "")])?).is_err());
        assert!(archive(pack(&[("../outside", "")])?).is_err());
        assert!(archive(pack(&[("other/shaders/final.fsh", "")])?).is_err());
        assert!(archive(vec![0; 64]).is_err());
        assert!(source(&vec![b'a'; 65537][..]).is_err());
        Ok(())
    }
}
