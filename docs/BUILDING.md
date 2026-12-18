# Building Velyx

Use stable Rust with Cargo, CMake 3.24 or newer, and a Windows x64 C++23 toolchain. The Rust workspace uses edition 2024. CMake builds the Rust client library, links it into the native client, then embeds that DLL, the icon, fonts and language files into the Rust launcher. Keep `Cargo.lock` under version control.

## Linux to Windows

Install Rust through rustup. Use a recent MinGW-w64 distribution with the POSIX threading model and C++23 support.

```bash
sudo apt install mingw-w64 cmake ninja-build
rustup target add x86_64-pc-windows-gnu
./build.sh
```

The standalone launcher is `build/bin/Velyx.exe`. Set `CMAKE_BUILD_PARALLEL_LEVEL=4` on a memory-constrained machine. Use `VELYX_PACK_126=OFF ./build.sh` to skip downloading compatibility data. Cargo still needs the locked crates available in its local cache to work offline.

## Windows

Install the Visual Studio 2022 C++ desktop workload, a Windows SDK and stable Rust for `x86_64-pc-windows-msvc`. Run `build.bat` or configure directly in PowerShell.

```powershell
cmake -B build -A x64 -DVELYX_TESTS=ON -DVELYX_PACK_126=ON
cmake --build build --config Release --parallel
```

The standalone launcher is `build/bin/Release/Velyx.exe`. You can move it to a different directory. Start it as the intended Windows user. It never bundles Minecraft or Xbox credentials.

## Tests

```bash
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
g++ -std=c++23 -Isrc tests/events.cpp -o /tmp/velyx-events
/tmp/velyx-events
node --check site/app.js
node --check site/catalog.js
```

On Windows, run the following after building with `VELYX_TESTS=ON`.

```powershell
./tools/test-windows.ps1
python tools/package_release.py build/bin/Release build dist
```

The script compiles the game fixture, runs the Windows tests including the process benchmark, exports both packs and checks the native registry. Set `VELYX_EXPORT_JAVA_PACK` and `VELYX_EXPORT_SHADER` to file paths to export the samples when running Cargo tests separately. The packager needs an empty destination. It checks both PE headers, matches the embedded client to the DLL, verifies each pack against its source, and writes license notices and SHA-256 sums.

The group test starts three short-lived copies of the fixture in temporary directories, checks their PIDs and account bindings, rejects duplicate launches and waits for shutdown. Two start together and a third goes through the secondary launcher protocol using the test user. The fixture checks rejected identities, concurrent process lifetimes and version-independent selection. No secondary logon or Xbox authentication occurs in CI. The resource pack test writes the standalone import next to the fixture when the export variable is set. The registry test loads real modules into a separate test process. It covers 64 module lifecycles, 24 HUD layouts, manual test reports, profile changes, Unicode paths, privacy controls, safe mode and listener lifetimes without starting a game. After an intentional registry or translation change, review the exported defaults, run `python tests/check_catalog.py build/modules.json --write`, rebuild and commit the updated Rust and website catalogs. The demo reads the same labels and IDs as the launcher.

The Rust pacing suite uses a synthetic clock to cover focus switches, power limits, sleeping and missed deadlines. To compare process matching on synthetic paths for 4, 16 and 64 instances, run the following command.

```bash
cargo test --release -p velyx-launcher benchmark_process_matching -- --ignored --nocapture
```

The benchmark covers path and package matching only. It excludes Windows process enumeration, launching, graphics and in-game FPS.

For interface development, `cargo run -p velyx-launcher` builds an unbundled launcher. On Linux set `VELYX_HOME` to a disposable directory. Windows client integration and UWP activation require the CMake build.

## Before a release

Use licensed installations and test worlds on a Windows machine. Run the [two-instance checklist](DEMARRAGE.md) for UWP and GDK, including a second Windows user for GDK. Confirm each gamertag, close one window, restart the launcher and check that the other PID survives. Repeat with the client enabled. Verify the menu, HUD, input, diagnostics, graphics backup and profile persistence in each game. Check Xbox build 1.26.52 separately for [issue #1](https://github.com/Wyze3306/Velyx/issues/1). A successful fixture test cannot verify Gaming Services, authentication or rendering.

## CMake options

| Option | Default | Effect |
| --- | --- | --- |
| `VELYX_BUILD_DLL` | `ON` | Build the native client and Rust client library |
| `VELYX_BUILD_LAUNCHER` | `ON` | Build the bundled launcher, requires the DLL |
| `VELYX_TESTS` | `OFF` | Build the native registry test |
| `VELYX_PACK_126` | `OFF` | Fetch the SHA-256 pinned Velyx v0.0.1 compatibility pack. The build scripts enable it |
| `VELYX_CONSOLE` | `OFF` | Enable the client debug console |
| `VELYX_WERROR` | `OFF` | Treat native compiler warnings as errors |
| `VELYX_CHANNEL` | `nightly` | Set the client update channel |
| `VELYX_CARGO_DIR` | `target` | Set the Cargo output directory |
