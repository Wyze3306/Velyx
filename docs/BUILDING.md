# Building Velyx

Use stable Rust with Cargo, Go 1.25 or newer, CMake 3.24 or newer, and a Windows x64 C++23 toolchain. The Rust workspace uses edition 2024. CMake builds the Rust client library, links it into the native client, then embeds that DLL, the icon, fonts and language files into the Rust launcher. Go builds `velyx-gdk.exe` from `src/gdk`, which installs downloaded versions of the game. The launcher embeds it too. Keep `Cargo.lock` under version control.

## Linux to Windows

Install Rust through rustup and Go from [go.dev](https://go.dev/dl). Use MinGW-w64 12 or later with POSIX threads, C++23 support and the Direct2D 1.3 headers. Older SDKs build the matrix path only.

```bash
sudo apt install mingw-w64 cmake ninja-build
rustup target add x86_64-pc-windows-gnu
./build.sh
```

The standalone launcher is `build/bin/Velyx.exe`. `build/bin/Velyx.dll` and `build/bin/Velyx-Injector.exe` form the client-only download: the DLL embeds its fonts, translations and compatibility data and unpacks them into `%APPDATA%\Velyx\assets` when no `assets` folder sits beside it. Set `CMAKE_BUILD_PARALLEL_LEVEL=4` on a memory-constrained machine. Use `VELYX_PACK_126=OFF ./build.sh` to skip downloading compatibility data. Cargo still needs the locked crates available in its local cache to work offline.

## Windows

Install the Visual Studio 2022 C++ desktop workload, a Windows SDK, Go and stable Rust for `x86_64-pc-windows-msvc`. Run `build.bat` or configure directly in PowerShell.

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
(cd src/gdk && GOOS=windows go vet ./...)
node --check site/app.js
node --check site/catalog.js
```

The logo lives in `assets/logo` as two SVG files, one in colour and one for tinting. After editing them, run `node tools/make-icons.cjs` to redraw every icon.

To test the bilingual website, run `node tests/site.cjs` with Playwright available to Node and its Chromium browser installed. Set `CHROMIUM_PATH` to use an existing Chromium executable. The test serves static assets through request interception, simulates a GitHub API outage and checks 13 viewport widths in both languages.

On Windows, run the following after building with `VELYX_TESTS=ON`.

```powershell
./tools/test-windows.ps1
python tools/package_release.py build/bin/Release dist
```

The script compiles the game fixture, runs the Windows tests including the process benchmark, checks the native registry and runs a Direct2D pixel test on the WARP software device. The latter prints a skip reason on unsupported devices. Then `tools/test-injection.ps1` starts a small Direct3D window named after the game, injects the DLL with the real injector, reads the client’s log to check that it started and drew, and makes sure a second injection is refused. The packager needs an empty destination. It checks the PE headers, matches the embedded client and installer to the files that were built, and writes the licence notices and SHA-256 sums. A release holds `Velyx.exe`, `Velyx.dll`, `Velyx-Injector.exe`, `Licenses.zip` and `SHA256SUMS.txt`, nothing else.

The group test starts three short-lived copies of the fixture in temporary directories, checks their PIDs and account bindings, rejects duplicate launches and waits for shutdown. Two start together and a third goes through the secondary launcher protocol using the test user. The fixture checks rejected identities, concurrent process lifetimes and version-independent selection. No secondary logon or Xbox authentication occurs in CI. The registry test loads real modules into a separate test process. It covers 73 module lifecycles, 29 HUD layouts, manual test reports, profile changes, Unicode paths, privacy controls, safe mode and listener lifetimes without starting a game. After an intentional registry or translation change, review the exported defaults, run `python tests/check_catalog.py build/modules.json --write`, rebuild and commit the updated Rust and website catalogs. The demo reads the same labels and IDs as the launcher.

The Rust pacing suite uses a synthetic clock to cover focus switches, power limits, sleeping and missed deadlines. To compare process matching on synthetic paths for 4, 16, 64 and 256 instances, run the following command.

```bash
cargo test --release -p velyx-launcher benchmark_process_matching -- --ignored --nocapture
```

The benchmark covers path and package matching only. It excludes Windows process enumeration, launching, graphics and in-game FPS.

To measure dispatch separately, build the benchmark twice with the same compiler options. Use the same source with each revision of the event bus. Compare medians on an idle machine. The benchmark checks callback counts, cancellation and pending registration.

```bash
g++ -O3 -std=c++23 -pthread -Isrc tests/event_bench.cpp -o /tmp/velyx-event-bench
/tmp/velyx-event-bench
```

Two tests stay idle until you ask for them. Set `VELYX_TEST_ONLINE=1` to read the real version list and the first megabyte of a package. Set `VELYX_TEST_SIGNED` to the path of an installed `Minecraft.Windows.exe` to check its signature, then the refusal of a changed copy.

```powershell
cargo test -p velyx-launcher real_ -- --ignored
```

For interface development, `cargo run -p velyx-launcher` builds an unbundled launcher. On Linux set `VELYX_HOME` to a disposable directory. Windows client integration and UWP activation require the CMake build.

## Before a release

Use licensed installations and test worlds on a Windows machine. Run the [two-instance checklist](DEMARRAGE.md) for UWP and GDK, including a second Windows user for GDK. Confirm each gamertag, close one window, restart the launcher and check that the other PID survives. Repeat with the client enabled. Sign in with an account that owns the game, download a version, stop halfway, continue and play it. Try an account without the game too. Verify the menu, HUD, input, diagnostics, graphics backup and profile persistence in each game. Check Xbox build 1.26.52 separately for [issue #1](https://github.com/Wyze3306/Velyx/issues/1). A successful fixture test cannot verify Gaming Services, authentication or rendering.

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
