include!("../../cmake/link_native.rs");

fn main() {
    println!("cargo:rustc-check-cfg=cfg(bundled)");
    println!("cargo:rerun-if-changed=../../cmake/link_native.rs");
    for key in ["VELYX_BRIDGE", "VELYX_CORE", "VELYX_ICON"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    // Cargo alone builds a window that sees no game, enough to work on its look.
    if std::env::var_os("VELYX_BRIDGE").is_some() {
        println!("cargo:rustc-cfg=bundled");
        link_native();
    }
}
