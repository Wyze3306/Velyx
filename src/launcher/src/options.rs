use crate::i18n::t;
use crate::{
    model::{Instance, Kind, write},
    platform,
};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Path, PathBuf};

/// GDK games keep one folder per account here, next to `Shared`.
pub(crate) fn users(preview: bool) -> Result<PathBuf> {
    let base = PathBuf::from(
        std::env::var_os("APPDATA").context(t("APPDATA is missing", "APPDATA manquant"))?,
    );
    Ok(base.join(if preview {
        "Minecraft Bedrock Preview/Users"
    } else {
        "Minecraft Bedrock/Users"
    }))
}

fn path(i: &Instance) -> Result<PathBuf> {
    if i.kind == Kind::Gdk {
        return Ok(users(false)?.join("Shared/games/com.mojang/minecraftpe/options.txt"));
    }
    let local = std::env::var_os("LOCALAPPDATA")
        .context(t("LOCALAPPDATA is missing", "LOCALAPPDATA manquant"))?;
    let state = i.package_state(Path::new(&local)).context(t(
        "Launch this instance once to verify its UWP package identity.",
        "Lance d’abord cette instance pour vérifier son identité UWP.",
    ))?;
    Ok(state.join("games/com.mojang/minecraftpe/options.txt"))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Preset {
    Fast,
    Balanced,
    Restore,
    Camera { bobbing: bool, shake: bool },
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
        let replacement = if let Preset::Camera { bobbing, shake } = preset {
            match key {
                "gfx_bobview" | "gfx_viewbobbing" if bobbing => "0",
                "gfx_camerashake" if shake => "0",
                _ => value,
            }
        } else {
            match key {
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
            }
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
            &fs::read(&backup).context(t("No backup available", "Aucune sauvegarde disponible"))?,
        )?;
        fs::remove_file(backup)?;
    } else {
        let text = fs::read_to_string(path).with_context(|| {
            crate::trf!(
                "Open and close the game once to create {}",
                "Ouvre puis ferme le jeu une première fois ({})",
                path.display()
            )
        })?;
        let output = patch(&text, preset);
        ensure!(
            output != text,
            t(
                "No settings need changing in this file.",
                "Aucun réglage à modifier dans ce fichier."
            )
        );
        if !backup.try_exists()? {
            write(&backup, text.as_bytes())?;
        }
        write(path, output.as_bytes())?;
    }
    Ok(())
}

pub fn from_patcher(root: &Path, i: &Instance) -> Result<()> {
    let conf = crate::patcher::Patcher::open(root)?;
    ensure!(
        conf.exists(),
        t(
            "No Patcher file to import.",
            "Aucun fichier Patcher à importer."
        )
    );
    let bobbing = conf.minimal_bobbing();
    let shake = conf.no_hurt_cam();
    ensure!(
        bobbing || shake,
        t(
            "Patcher has no motion reduction options enabled.",
            "Aucune réduction des mouvements activée dans Patcher."
        )
    );
    apply(root, i, Preset::Camera { bobbing, shake })
}

pub fn apply(root: &Path, i: &Instance, preset: Preset) -> Result<()> {
    let processes = platform::processes()?;
    ensure!(
        platform::pid(root, i, &processes).is_none()
            && (i.kind != Kind::Gdk || processes.is_empty()),
        t(
            "Close all games using this file before changing these options.",
            "Ferme les jeux qui utilisent ce fichier avant de modifier les options."
        )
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
    fn camera_import_limits_changes_to_existing_preferences() {
        let input = "gfx_viewbobbing:1\r\ngfx_vsync:1\r\ngfx_camerashake:1";
        assert_eq!(
            patch(
                input,
                Preset::Camera {
                    bobbing: true,
                    shake: false
                }
            ),
            input.replacen(":1", ":0", 1)
        );
        assert_eq!(
            patch(
                input,
                Preset::Camera {
                    bobbing: false,
                    shake: true
                }
            ),
            input.replace("shake:1", "shake:0")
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
