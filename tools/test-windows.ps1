$ErrorActionPreference = 'Stop'
rustc --edition 2024 tests/game_fixture.rs -o build/fixture.exe
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:VELYX_TEST_GAME = (Resolve-Path build/fixture.exe).Path
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-Ctarget-feature=+crt-static"
$env:VELYX_EXPORT_JAVA_PACK = Join-Path (Resolve-Path build).Path "Velyx-Java.mcpack"
$env:VELYX_EXPORT_SHADER = Join-Path (Resolve-Path build).Path "Velyx-Soleil.zip"
$env:VELYX_EXPORT_AURORE = Join-Path (Resolve-Path build).Path "Velyx-Aurore.zip"
cargo test --release --target x86_64-pc-windows-msvc --workspace --locked -- --include-ignored
if ($LASTEXITCODE) { exit $LASTEXITCODE }
build/bin/Release/velyx_modules_test.exe build/modules.json
if ($LASTEXITCODE) { exit $LASTEXITCODE }
build/bin/Release/velyx_lut_warp_test.exe
if ($LASTEXITCODE) { exit $LASTEXITCODE }
python tests/check_catalog.py build/modules.json
if ($LASTEXITCODE) { exit $LASTEXITCODE }
