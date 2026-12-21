use std::{env, fs, path::Path};

include!("../../cmake/link_native.rs");

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled)");
    println!("cargo:rerun-if-changed=../../cmake/link_native.rs");
    for key in [
        "VELYX_BRIDGE",
        "VELYX_CORE",
        "VELYX_DLL",
        "VELYX_GDK",
        "VELYX_ICON",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    println!("cargo:rerun-if-env-changed=VELYX_COMPAT");
    let Ok(dll) = env::var("VELYX_DLL") else {
        return;
    };
    println!("cargo:rustc-cfg=bundled");
    println!("cargo:rerun-if-changed={dll}");
    link_native();
    let dir = Path::new("../../assets");
    let mut files = vec![
        "icon.png".to_string(),
        "signatures/README.md".into(),
        "signatures/template.json".into(),
    ];
    for group in ["fonts", "lang"] {
        println!("cargo:rerun-if-changed=../../assets/{group}");
        for entry in fs::read_dir(dir.join(group)).unwrap() {
            let item = entry.unwrap();
            if item.file_type().unwrap().is_file() {
                files.push(format!("{group}/{}", item.file_name().to_string_lossy()));
            }
        }
    }
    files.sort();
    let mut source = String::from("static ASSETS: &[(&str, &[u8])] = &[\n");
    for name in files {
        let path = dir.join(&name).canonicalize().unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
        source.push_str(&format!("({name:?},include_bytes!({path:?})),\n"));
    }
    if let Ok(path) = env::var("VELYX_COMPAT")
        && !path.is_empty()
    {
        println!("cargo:rerun-if-changed={path}");
        source.push_str(&format!(
            r#"("compat/1.26.json",include_bytes!({path:?})),"#
        ));
    }
    source.push_str("];\n");
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("assets.rs"),
        source,
    )
    .unwrap();
}
