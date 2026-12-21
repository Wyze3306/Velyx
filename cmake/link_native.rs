// Shared by the build scripts of the launcher and the injector: puts the C++ side of
// the CMake build (bridge, core, icon) into the executable cargo links.
fn link_native() {
    use std::env;
    for key in ["VELYX_BRIDGE", "VELYX_CORE", "VELYX_ICON"] {
        let path = env::var(key).unwrap();
        println!("cargo:rerun-if-changed={path}");
        println!("cargo:rustc-link-arg={path}");
    }
    let gnu = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "gnu";
    if gnu {
        for lib in [
            "stdc++",
            "winpthread",
            "gcc",
            "gcc_eh",
            "mingwex",
            "msvcrt",
            "mingwex",
            "msvcrt",
        ] {
            println!("cargo:rustc-link-arg=-l:lib{lib}.a");
        }
    }
    for lib in [
        "ole32", "oleaut32", "uuid", "advapi32", "shell32", "shlwapi", "psapi", "user32",
        "kernel32",
    ] {
        if gnu {
            println!("cargo:rustc-link-arg=-l{lib}");
        } else {
            println!("cargo:rustc-link-arg={lib}.lib");
        }
    }
}
