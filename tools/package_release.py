"""Verify the exact binaries and optional packs before publishing them."""

import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import zipfile


ROOT = Path(__file__).resolve().parents[1]


def verify_pe(file):
    data = file.read_bytes()
    pe = int.from_bytes(data[60:64], "little")
    if data[:2] != b"MZ" or data[pe:pe + 6] != b"PE\0\0\x64\x86":
        raise ValueError(f"{file} is not a Windows x64 executable")
    return data


def verify_pack(file, folder, extra=None):
    expected = {p.relative_to(folder).as_posix(): p for p in folder.rglob("*") if p.is_file()}
    expected.update(extra or {})
    with zipfile.ZipFile(file) as archive:
        if sorted(archive.namelist()) != sorted(expected):
            raise ValueError(f"Unexpected files in {file}")
        for name, source in expected.items():
            if archive.read(name) != source.read_bytes():
                raise ValueError(f"Stale {name} in {file}")


def notices(output, target):
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1",
         "--filter-platform", target], cwd=ROOT,
    )
    packages = json.loads(metadata)["packages"]
    with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED, strict_timestamps=False) as archive:
        archive.write(ROOT / "LICENSE", "Velyx-GPL-3.0.txt")
        archive.write(ROOT / "external/minhook/LICENSE.txt", "MinHook.txt")
        archive.write(ROOT / "external/json/LICENSE.MIT", "nlohmann-json.txt")
        for path in (ROOT / "assets/fonts").glob("OFL*.txt"):
            archive.write(path, "fonts/" + path.name)
        summary = []
        for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
            if not package["source"]:
                continue
            name = package["name"] + "-" + package["version"]
            url = package["repository"] or "https://crates.io/crates/" + package["name"]
            summary.append(f'{name}   {package["license"] or "See crate"}   {url}')
            folder = Path(package["manifest_path"]).parent
            for path in sorted(folder.iterdir()):
                if path.is_file() and path.name.lower().startswith(
                    ("license", "licence", "notice", "copying", "copyright", "unlicense", "ofl")
                ):
                    archive.write(path, f"crates/{name}/{path.name}")
            for path in sorted((folder / "fonts").glob("*.txt")):
                archive.write(path, f"crates/{name}/fonts/{path.name}")
        archive.writestr("Rust-dependencies.txt", "\n".join(summary) + "\n")


def package(binary_dir, packs, dist, target="x86_64-pc-windows-msvc"):
    version = re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]
    if f"VERSION {version}\n" not in (ROOT / "CMakeLists.txt").read_text(encoding="utf-8"):
        raise ValueError("Cargo and CMake versions differ")
    exe = binary_dir / "Velyx.exe"
    client = binary_dir / "Velyx.dll"
    java = packs / "Velyx-Java.mcpack"
    soleil = packs / "Velyx-Soleil.zip"
    aurore = packs / "Velyx-Aurore.zip"
    if verify_pe(client) not in verify_pe(exe):
        raise ValueError("Launcher does not include the matching client")
    verify_pack(java, ROOT / "packs/velyx-java",
                {"pack_icon.png": ROOT / "assets/icon_with_background.png"})
    verify_pack(soleil, ROOT / "packs/soleil")
    verify_pack(aurore, ROOT / "packs/aurore")
    dist.mkdir(exist_ok=True, parents=True)
    if any(dist.iterdir()):
        raise ValueError("Use an empty output directory")
    for path in (exe, client, java, soleil, aurore):
        shutil.copyfile(path, dist / path.name)
    notices(dist / "Licenses.zip", target)
    hashes = []
    for path in sorted(dist.iterdir()):
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        hashes.append(f"{digest}  {path.name}\n")
    (dist / "SHA256SUMS.txt").write_bytes("".join(hashes).encode("ascii"))
    print("".join(hashes))


if __name__ == "__main__":
    package(*(Path(arg) for arg in sys.argv[1:4]), *sys.argv[4:])
