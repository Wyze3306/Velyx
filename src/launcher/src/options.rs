use crate::{
    model::{Instance, Kind, write},
    platform,
};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Path, PathBuf};

fn path(i: &Instance) -> Result<PathBuf> {
    if i.kind == Kind::Gdk {
        let base = PathBuf::from(std::env::var_os("APPDATA").context("APPDATA manquant")?);
        return Ok(
            base.join("Minecraft Bedrock/Users/Shared/games/com.mojang/minecraftpe/options.txt")
        );
    }
    let family = &i.package_family_name;
    ensure!(
        family
            .to_lowercase()
            .starts_with(&format!("velyx.{}_", i.id.to_lowercase()))
            && family
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c)),
        "Lance d’abord cette instance pour vérifier son identité UWP."
    );
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA manquant")?);
    Ok(dir
        .join("Packages")
        .join(family)
        .join("LocalState/games/com.mojang/minecraftpe/options.txt"))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Preset {
    Fast,
    Balanced,
    Restore,
}

fn patch(input: &str, preset: Preset) -> String {
    let fast = preset == Preset::Fast;
    let mut result = String::new();
    if input.starts_with('\u{feff}') {
        result.push('\u{feff}');
    }
    for line in input.trim_start_matches('\u{feff}').split_inclusive('\n') {
        let raw = line.trim_end_matches(['\n', '\r']);
        let Some((key, value)) = raw.split_once(':') else {
            result.push_str(line);
            continue;
        };
        let replacement = match key {
            "gfx_viewdistance" => match value.parse::<u32>() {
                Ok(n) if n > 32 => {
                    if fast {
                        "96"
                    } else {
                        "160"
                    }
                }
                Ok(n) if n > 0 => {
                    if fast {
                        "6"
                    } else {
                        "10"
                    }
                }
                _ => value,
            },
            "gfx_fancygraphics"
            | "gfx_fancyleaves"
            | "gfx_transparentleaves"
            | "gfx_vsync"
            | "gfx_texel_aa_enabled" => "0",
            "gfx_msaa" => "1",
            "gfx_smoothlighting" => {
                if fast {
                    "0"
                } else {
                    "1"
                }
            }
            "gfx_render_clouds"
            | "gfx_renderclouds"
            | "gfx_particleviewdistance"
            | "gfx_bobview"
            | "gfx_viewbobbing"
            | "gfx_screenanimations"
            | "gfx_camerashake"
                if fast =>
            {
                "0"
            }
            _ => value,
        };
        result.push_str(key);
        result.push(':');
        result.push_str(replacement);
        result.push_str(&line[raw.len()..]);
    }
    result
}

fn apply_to(path: &Path, preset: Preset) -> Result<()> {
    let backup = path.with_file_name("options.velyx-backup.txt");
    if preset == Preset::Restore {
        write(
            path,
            &fs::read(&backup).context("Aucune sauvegarde disponible")?,
        )?;
        fs::remove_file(backup)?;
    } else {
        let text = fs::read_to_string(path).with_context(|| {
            format!(
                "Ouvre puis ferme le jeu une première fois ({})",
                path.display()
            )
        })?;
        let output = patch(&text, preset);
        ensure!(output != text, "Aucun réglage à modifier dans ce fichier.");
        if !backup.try_exists()? {
            write(&backup, text.as_bytes())?;
        }
        write(path, output.as_bytes())?;
    }
    Ok(())
}

pub fn apply(root: &Path, i: &Instance, preset: Preset) -> Result<()> {
    let processes = platform::processes()?;
    ensure!(
        platform::pid(root, i, &processes).is_none()
            && (i.kind != Kind::Gdk || processes.is_empty()),
        "Ferme les jeux qui utilisent ce fichier avant de modifier les options."
    );
    apply_to(&path(i)?, preset)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_distance_units_and_untouched_lines() {
        let original = "\u{feff}gfx_viewdistance:192\r\n# test\r\nk:a:b\r\ngfx_transparentleaves:1";
        assert_eq!(
            patch(original, Preset::Fast),
            original
                .replace("192", "96")
                .replace("leaves:1", "leaves:0")
        );
        assert_eq!(
            patch("gfx_viewdistance:12\n", Preset::Balanced),
            "gfx_viewdistance:10\n"
        );
        assert_eq!(
            patch("gfx_viewdistance:20x\n", Preset::Fast),
            "gfx_viewdistance:20x\n"
        );
    }
    #[test]
    fn restore_keeps_original_across_presets() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("options.txt");
        let text = "gfx_viewdistance:16\r\ngfx_vsync:1";
        fs::write(&path, text).unwrap();
        apply_to(&path, Preset::Fast).unwrap();
        apply_to(&path, Preset::Balanced).unwrap();
        apply_to(&path, Preset::Restore).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), text);
    }
}
