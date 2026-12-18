//! Optional Bedrock resource pack. Import and activation belong to Minecraft.
#[cfg(windows)]
use crate::i18n::t;
use crate::model;
use anyhow::Result;
use std::io::{Cursor, Write};
use std::path::Path;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const FILES: [(&str, &[u8]); 3] = [
    (
        "manifest.json",
        include_bytes!("../../../packs/velyx-java/manifest.json"),
    ),
    (
        "animations/velyx_java.animation.json",
        include_bytes!("../../../packs/velyx-java/animations/velyx_java.animation.json"),
    ),
    (
        "pack_icon.png",
        include_bytes!("../../../assets/icon_with_background.png"),
    ),
];

fn pack() -> Result<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, data) in FILES {
        zip.start_file(name, options)?;
        zip.write_all(data)?;
    }
    Ok(zip.finish()?.into_inner())
}

pub fn export(root: &Path) -> Result<String> {
    let path = root.join("packs/Velyx-Java.mcpack");
    crate::files::managed(path.parent().unwrap())?;
    model::write(&path, &pack()?)?;
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let file = crate::platform::wide(path.as_os_str());
        let result = unsafe {
            ShellExecuteW(
                null_mut(),
                windows_sys::w!("open"),
                file.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if result as isize > 32 {
            return Ok(t(
                "After importing, enable Velyx · Java Motion in Settings → Global Resources.",
                "Après l’import, active Velyx · Java Motion dans Paramètres → Ressources globales.",
            )
            .into());
        }
    }
    Ok(crate::trf!(
        "Open {} with Minecraft, then enable the pack in Global Resources.",
        "Ouvre {} avec Minecraft, puis active le pack dans les ressources globales.",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::io::Read;

    #[test]
    fn original_motion_pack_is_a_standalone_resource_archive() -> Result<()> {
        let bytes = pack()?;
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes))?;
        assert_eq!(archive.len(), 3);
        for (file, expected) in FILES {
            let mut data = Vec::new();
            archive.by_name(file)?.read_to_end(&mut data)?;
            assert_eq!(expected, data);
        }
        let manifest: Value = serde_json::from_slice(FILES[0].1)?;
        assert_eq!(manifest["modules"][0]["type"], "resources");
        assert_ne!(manifest["modules"][0]["uuid"], manifest["header"]["uuid"]);
        let doc: Value = serde_json::from_slice(FILES[1].1)?;
        let animations = doc["animations"].as_object().unwrap();
        assert_eq!(animations.len(), 3);
        for (motion, bone) in [
            ("attack_rotation", "rightarm"),
            ("attack_rotation_item", "rightitem"),
            ("walk", "rightarm"),
            ("walk", "leftarm"),
        ] {
            let pose =
                &animations[&format!("animation.player.first_person.{motion}")]["bones"][bone];
            for property in ["position", "rotation"] {
                assert_eq!(pose[property].as_array().unwrap().len(), 3);
            }
        }
        if let Some(path) = std::env::var_os("VELYX_EXPORT_JAVA_PACK") {
            model::write(Path::new(&path), &bytes)?;
        }
        Ok(())
    }
}
