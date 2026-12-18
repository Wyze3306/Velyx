// A short-lived windowless stand-in for the Windows process tracking test.
#![windows_subsystem = "windows"]
fn main() {
    std::fs::write("started.txt", std::process::id().to_string()).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !std::path::Path::new("stop").exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
