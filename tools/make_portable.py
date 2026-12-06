"""Builds the portable folder (and a zip of it) of the dictation: copy it to another Windows PC and run
tinyasr-ptt.exe (icon in the tray; the first start opens the settings window listening for the button).

python -X utf8 tools/make_portable.py [--out dist]

Takes: tinyasr-ptt.exe built without target-cpu=native (CARGO_TARGET_DIR=target-portable, so it runs on any x86-64
CPU; cargo runs every time and is a no-op when nothing changed), the model the settings name (default
models/en-ru-uk.tzf) and the paragraph model beside it (tinypar.tpar; unpacked from vendor/tinyasr/models when it is
not there), the licenses of tinyasr, earshot and every Rust crate the exe links (their license files from
the cargo registry, THIRD-PARTY.txt lists each crate with its license). No settings file: the first start makes one
next to the exe.

Run it through tools/build-low.ps1 so the build stays gentle on a PC in use. Writes
<out>/tinyasr-ptt-<version>/ (version from crates/app/Cargo.toml; replaced on every run) and a zip of it. Check it with
tools/check_portable.py.
"""
import argparse
import gzip
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP_CRATE = ROOT / "crates" / "app"
TARGET = ROOT / "target-portable"
DEFAULT_MODEL = "models/en-ru-uk.tzf"
PARAGRAPH_MODEL = "tinypar.tpar"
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


def build_exe() -> Path:
    env = {**os.environ, "RUSTFLAGS": "", "CARGO_TARGET_DIR": str(TARGET)}  # RUSTFLAGS beats .cargo's native
    run([cargo(), "build", "--release", "--locked", "-p", "tinyasr-ptt"], env=env, cwd=ROOT)
    return TARGET / "release" / "tinyasr-ptt.exe"


def model_file() -> Path:
    """The model the developer's settings name (the default when there are none)."""
    s = ROOT / "tinyasr-ptt.json"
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
    """Packages behind the exe: normal dependencies of tinyasr-ptt with the features this build enables, for Windows
    x64 (cargo tree; proc-macro crates included, build and dev dependencies not), nothing of this workspace.
    cargo metadata alone would list the features of the whole workspace at once."""
    tree = run([cargo(), "tree", "-p", "tinyasr-ptt", "-e", "normal", "--target", "x86_64-pc-windows-msvc",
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
    shutil.copy2(ROOT / "licenses" / "earshot-MIT.txt", lic / "earshot-MIT.txt")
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
    if apache:
        shutil.copy(apache, lic / "Apache-2.0.txt")
    head = ("Rust crates linked into tinyasr-ptt.exe and their licenses; the license texts are in crates\\.\n"
            "tinyasr (GPL-3.0) and earshot (MIT) are in this folder.\n\n")
    foot = ("\nThese crates publish no license file of their own; their license is the one named above "
            "(GPL-3.0 text: tinyasr-GPL-3.0.txt, Apache-2.0 text: Apache-2.0.txt):\n" + "\n".join(missing) + "\n"
            if missing else "")
    (lic / "THIRD-PARTY.txt").write_text(head + "\n".join(rows) + "\n" + foot, encoding="utf-8", newline="\r\n")
    print(f"licenses: {len(rows)} crates" + (f"; no license file in: {', '.join(missing)}" if missing else ""))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    a = p.parse_args()
    out = a.out.resolve() / f"tinyasr-ptt-{version()}"
    exe = build_exe()
    model = model_file()
    if not model.is_file():
        sys.exit(f"model not found: {model}")
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    shutil.copy2(exe, out / exe.name)
    (out / "models").mkdir()
    shutil.copy2(model, out / "models" / Path(DEFAULT_MODEL).name)
    shutil.copy2(paragraph_model(model), out / "models" / PARAGRAPH_MODEL)
    copy_licenses(out / "LICENSES")
    z = shutil.make_archive(str(out), "zip", out.parent, out.name)
    size = sum(f.stat().st_size for f in out.rglob("*") if f.is_file())
    print(f"\n{out}  ({size / 2**20:.0f} MB, exe {exe.stat().st_size / 2**20:.1f} MB)\n"
          f"{z}  ({Path(z).stat().st_size / 2**20:.0f} MB)")


if __name__ == "__main__":
    main()
