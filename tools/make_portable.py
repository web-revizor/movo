"""Builds the portable folder (and a zip of it) of the dictation: copy it to another Windows PC and run
movo.exe (icon in the tray; the first start opens the settings window listening for the button). movo-cli.exe beside it
gives the records the user opened to agents (crates/cli).

python -X utf8 tools/make_portable.py [--out dist]

Takes: movo.exe and movo-cli.exe built without target-cpu=native (CARGO_TARGET_DIR=target-portable, so it runs on any x86-64
CPU; cargo runs every time and is a no-op when nothing changed; the home folder, cargo registry and checkout paths
in it are mapped to neutral names, the C runtime is linked in, and the build stops if the user name is
still inside or it needs a DLL of the Visual C++ Redistributable), the model the settings name (default
models/en-ru-uk.tzf) and the paragraph model beside it (tinypar.tpar; unpacked from vendor/tinyasr/models when it is
not there), the speaker models beside them (models/segmentation.onnx: pyannote segmentation-3.0, MIT;
models/embedding.onnx: 3D-Speaker CAM++ VoxCeleb, Apache-2.0; from models/diarize, which
tools/fetch_diarize_models.py --emb 3dspeaker-campp-vox fills), sherpa-onnx-c-api.dll and onnxruntime.dll beside the exe
(the sherpa-onnx crate's build puts them next to it), the licenses of tinyasr, earshot, the models, ONNX Runtime and
every Rust crate they link (their license files from the cargo registry, THIRD-PARTY.txt lists each crate with its
license). No settings file: the first start makes one next to the exe.

Run it through tools/build-low.ps1 so the build stays gentle on a PC in use. Writes
<out>/movo-<version>/ (version from crates/app/Cargo.toml; replaced on every run) and a zip of it. Check it with
tools/check_portable.py.
"""
import argparse
import gzip
import json
import os
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP_CRATE = ROOT / "crates" / "app"
TARGET = ROOT / "target-portable"
# built and shipped together
PROGRAMS = ["movo", "movo-cli"]
DEFAULT_MODEL = "models/en-ru-uk.tzf"
PARAGRAPH_MODEL = "tinypar.tpar"
DIARIZE = ROOT / "models" / "diarize"
# shipped name -> file in models/diarize
SPEAKER_MODELS = {"segmentation.onnx": "segmentation.onnx", "embedding.onnx": "3dspeaker-campp-vox.onnx"}
# loaded by the speaker labels (crates/diarize), by full path beside the exe
DLLS = ["sherpa-onnx-c-api.dll", "onnxruntime.dll"]
# license files of the parts that are not Rust crates, from licenses/
OTHER_LICENSES = ["earshot-MIT.txt", "pyannote-segmentation-3.0-MIT.txt", "3D-Speaker-CAMPP-VoxCeleb-model-card.md", "onnxruntime-MIT.txt"]
LICENSE_FILE = re.compile(r"^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)", re.I)


def run(cmd: list, **kw) -> subprocess.CompletedProcess:
    print("$", " ".join(map(str, cmd)), flush=True)
    return subprocess.run(list(map(str, cmd)), check=True, **kw)


def cargo() -> Path:
    c = Path.home() / ".cargo" / "bin" / "cargo.exe"
    return c if c.exists() else Path(shutil.which("cargo") or sys.exit("cargo not found"))


def version() -> str:
    text = (APP_CRATE / "Cargo.toml").read_text(encoding="utf-8")
    return re.search(r'^version = "([^"]+)"', text, re.M).group(1)


def private_paths() -> list[str]:
    """Folders of this PC whose names (the user name among them) must not end up in a published file."""
    cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
    return [str(Path.home()), str(cargo_home), str(ROOT)]


def packages() -> list[str]:
    return [a for n in PROGRAMS for a in ("-p", n)]


def build_exe() -> Path:
    """Builds the programs, gives movo.exe; the rest of `PROGRAMS` are beside it."""
    # the source paths rustc writes into the exe (panic places, file!()) name the cargo registry under the user's
    # home and this checkout: mapped to neutral names; the last matching mapping wins, so the most specific goes last
    home, cargo_home, root = private_paths()
    remap = [f"--remap-path-prefix={home}=~", f"--remap-path-prefix={cargo_home}=cargo", f"--remap-path-prefix={root}=movo"]
    # the encoded form keeps paths with spaces whole; it beats .cargo's native target-cpu
    # a clean Windows has no VCRUNTIME140.dll, so the C runtime goes into the exe
    flags = [*remap, "-C", "target-feature=+crt-static"]
    env = {**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags), "CARGO_TARGET_DIR": str(TARGET)}
    env.pop("RUSTFLAGS", None)
    # C code in crates (aws-lc under velopack's https client) writes __FILE__ too: MSVC trims these prefixes off it
    trim = " ".join(f"/d1trimfile:{p}\\" for p in (cargo_home, root))
    env["CFLAGS"] = env["CXXFLAGS"] = trim
    run([cargo(), "build", "--release", "--locked", *packages()], env=env, cwd=ROOT)
    exe = TARGET / "release" / "movo.exe"
    programs = [exe.with_name(f"{n}.exe") for n in PROGRAMS]
    for f in programs:
        check_no_private_paths(f)
    for f in (*programs, *(exe.parent / d for d in DLLS)):
        check_no_redistributable(f)
    return exe


def imported_dlls(f: Path) -> list[str]:
    """Names in the import and delay-import tables of a 64-bit exe or DLL."""
    data = f.read_bytes()
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    sections, optional = struct.unpack_from("<H", data, pe + 6)[0], struct.unpack_from("<H", data, pe + 20)[0]
    if data[pe:pe + 4] != b"PE\0\0" or struct.unpack_from("<H", data, pe + 24)[0] != 0x20B:
        sys.exit(f"{f} is not a 64-bit program")
    table = [struct.unpack_from("<4I", data, pe + 24 + optional + 40 * n + 8) for n in range(sections)]

    def offset(rva: int) -> int:
        return next(rva - start + raw for size, start, raw_size, raw in table if start <= rva < start + max(size, raw_size))

    names = []
    # data directory index, descriptor size, place of the DLL name's address in it
    for directory, step, at in ((1, 20, 12), (13, 32, 4)):
        rva = struct.unpack_from("<I", data, pe + 24 + 112 + 8 * directory)[0]
        pos = offset(rva) if rva else None
        while pos is not None and (name := struct.unpack_from("<I", data, pos + at)[0]):
            start = offset(name)
            names.append(data[start:data.index(b"\0", start)].decode("ascii"))
            pos += step
    return names


def check_no_redistributable(f: Path) -> None:
    """Stops when the file loads a DLL of the Visual C++ Redistributable: without it the program would not start.
    Reads the import tables, not the text: the changelog inside the exe may name such a DLL."""
    found = [n for n in imported_dlls(f) if re.match(r"(?i)(vcruntime|msvcp|concrt|vcomp)\d", n)]
    if found:
        sys.exit(f"{f} needs the Visual C++ Redistributable: {found}")


def check_no_private_paths(f: Path) -> None:
    data = f.read_bytes()
    found = [p for p in private_paths() + [Path.home().name] for enc in ("utf-8", "utf-16-le")
             if p.encode(enc) in data or p.replace("\\", "/").encode(enc) in data]
    if found:
        sys.exit(f"{f} still holds private paths or the user name: {sorted(set(found))}")


def model_file() -> Path:
    """The model the developer's settings name (the default when there are none)."""
    s = ROOT / "movo.json"
    m = json.loads(s.read_text(encoding="utf-8")).get("model", DEFAULT_MODEL) if s.exists() else DEFAULT_MODEL
    return Path(m) if Path(m).is_absolute() else ROOT / m


def paragraph_model(model: Path) -> Path:
    """tinypar.tpar beside the model (as the program looks for it), unpacked there from tinyasr's models first if missing."""
    p = model.with_name(PARAGRAPH_MODEL)
    if not p.is_file():
        with gzip.open(ROOT / "vendor" / "tinyasr" / "models" / (PARAGRAPH_MODEL + ".gz"), "rb") as f, open(p, "wb") as o:
            shutil.copyfileobj(f, o)
    return p


def shipped_crates() -> list[dict]:
    """Packages behind the programs: their normal dependencies with the features this build enables, for Windows
    x64 (cargo tree; proc-macro crates included, build and dev dependencies not), nothing of this workspace.
    cargo metadata alone would list the features of the whole workspace at once."""
    tree = run([cargo(), "tree", *packages(), "-e", "normal", "--target", "x86_64-pc-windows-msvc",
                "--prefix", "none", "--format", "{p}", "--locked"], cwd=ROOT, capture_output=True, text=True,
               encoding="utf-8").stdout
    used = {tuple(ln.split()[:2]) for ln in tree.splitlines() if ln.strip()}  # ("name", "v1.2.3")
    meta = json.loads(run([cargo(), "metadata", "--format-version", "1", "--locked"], cwd=ROOT,
                          capture_output=True, text=True, encoding="utf-8").stdout)
    members = set(meta["workspace_members"])
    return sorted((p for p in meta["packages"] if (p["name"], "v" + p["version"]) in used and p["id"] not in members),
                  key=lambda p: (p["name"], p["version"]))


def copy_licenses(lic: Path):
    lic.mkdir()
    shutil.copy2(ROOT / "vendor" / "tinyasr" / "LICENSE", lic / "tinyasr-GPL-3.0.txt")
    for name in OTHER_LICENSES:
        shutil.copy2(ROOT / "licenses" / name, lic / name)
    crates, rows, missing, apache = lic / "crates", [], [], None
    for p in shipped_crates():
        src = Path(p["manifest_path"]).parent
        files = [f for f in src.iterdir() if f.is_file() and LICENSE_FILE.match(f.name)]
        if p.get("license_file"):
            lf = src / p["license_file"]
            if lf.is_file() and lf not in files:
                files.append(lf)
        rows.append(f"{p['name']} {p['version']}\t{p.get('license') or 'see its license file'}")
        if not files:
            missing.append(f"{p['name']} {p['version']}")
            continue
        d = crates / f"{p['name']}-{p['version']}"
        d.mkdir(parents=True)
        for f in files:
            shutil.copy(f, d / f.name)  # registry files are dated 1970, which zip cannot store
            if apache is None and "apache" in f.name.lower():
                apache = f
    if not apache:
        sys.exit("no Apache-2.0 license text among the crates (sherpa-onnx's is expected)")
    shutil.copy(apache, lic / "Apache-2.0.txt")
    head = ("Rust crates linked into movo.exe and movo-cli.exe and their licenses; the license texts are in crates\\.\n"
            "In this folder: tinyasr (GPL-3.0), earshot (MIT), ONNX Runtime (onnxruntime.dll, MIT) and the speaker\n"
            "models: models\\segmentation.onnx is pyannote segmentation-3.0 (MIT), models\\embedding.onnx is 3D-Speaker\n"
            "CAM++ VoxCeleb (Apache-2.0: Apache-2.0.txt; its model card: 3D-Speaker-CAMPP-VoxCeleb-model-card.md).\n"
            "sherpa-onnx-c-api.dll is sherpa-onnx (Apache-2.0), listed with its crate below.\n\n")
    foot = ("\nThese crates publish no license file of their own; their license is the one named above "
            "(GPL-3.0 text: tinyasr-GPL-3.0.txt, Apache-2.0 text: Apache-2.0.txt):\n" + "\n".join(missing) + "\n"
            if missing else "")
    (lic / "THIRD-PARTY.txt").write_text(head + "\n".join(rows) + "\n" + foot, encoding="utf-8", newline="\r\n")
    print(f"licenses: {len(rows)} crates" + (f"; no license file in: {', '.join(missing)}" if missing else ""))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    a = p.parse_args()
    out = a.out.resolve() / f"movo-{version()}"
    exe = build_exe()
    model = model_file()
    if not model.is_file():
        sys.exit(f"model not found: {model}")
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    for n in PROGRAMS:
        shutil.copy2(exe.with_name(f"{n}.exe"), out / f"{n}.exe")
    (out / "models").mkdir()
    shutil.copy2(model, out / "models" / Path(DEFAULT_MODEL).name)
    shutil.copy2(paragraph_model(model), out / "models" / PARAGRAPH_MODEL)
    for shipped, src in SPEAKER_MODELS.items():
        if not (DIARIZE / src).is_file():
            sys.exit(f"speaker model not found: {DIARIZE / src} (python -X utf8 tools/fetch_diarize_models.py --emb 3dspeaker-campp-vox)")
        shutil.copy2(DIARIZE / src, out / "models" / shipped)
    for dll in DLLS:
        if not (exe.parent / dll).is_file():
            sys.exit(f"{dll} not found beside {exe}")
        shutil.copy2(exe.parent / dll, out / dll)
    copy_licenses(out / "LICENSES")
    z = shutil.make_archive(str(out), "zip", out.parent, out.name)
    size = sum(f.stat().st_size for f in out.rglob("*") if f.is_file())
    print(f"\n{out}  ({size / 2**20:.0f} MB, exe {exe.stat().st_size / 2**20:.1f} MB)\n"
          f"{z}  ({Path(z).stat().st_size / 2**20:.0f} MB)")


if __name__ == "__main__":
    main()
