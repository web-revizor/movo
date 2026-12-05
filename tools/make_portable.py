"""Builds a portable folder (and a zip of it) of the tinyasr dictation: copy it to another Windows PC and run
start-tinyasr.cmd (icon in the tray; the first start opens the button-learning window; right click → Змінити кнопку…
/ Вийти). learn-button.cmd learns the button without starting.

.venv/Scripts/python.exe -X utf8 tools/make_portable.py [--out dist]

Takes: the uv-managed CPython 3.12 this venv was made from (relocatable, has tkinter), the Python packages the
dictation imports (pinned to the venv's versions, installed with `uv pip install --target`), tinyasr.dll and
ten_vad.dll built without target-cpu=native (engines/tinyasr-dll/target-portable; cargo runs every time), the model
from tinyasr-ptt.json, the dictation scripts and icons, and the licenses. Settings are copied from tinyasr-ptt.json
with relative dll / model paths and "tray": true.

Writes <out>/tinyasr-portable-<VERSION>/ (VERSION from dictate.py; replaced on every run) and a zip of it. Check it with
tools/check_portable.py. For personal use only: TEN VAD's
license does not allow public redistribution together with the GPL code (dev-docs/licenses.md).
"""
import argparse
import importlib.metadata as md
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
APP = ROOT / "engines" / "tinyasr_ptt"
DLL_CRATE = ROOT / "engines" / "tinyasr-dll"
DLL_TARGET = DLL_CRATE / "target-portable"
PACKAGES = ["numpy", "pillow", "soxr", "sounddevice", "pyperclip"]
SKIP_SCRIPTS = {"hid_sniff.py"}  # dev diagnostics; test_*.py are skipped too
PY_SKIP = {"Lib/test", "Lib/site-packages", "Lib/idlelib", "Lib/ensurepip", "Lib/EXTERNALLY-MANAGED", "include",
           "libs", "Scripts", "DLLs/_testclinic.pyd"}

START = '@echo off\r\nstart "" "%~dp0python\\pythonw.exe" -I -X utf8 "%~dp0engines\\tinyasr_ptt\\dictate.py"\r\n'
LEARN = ('@echo off\r\n"%~dp0python\\python.exe" -I -X utf8 "%~dp0engines\\tinyasr_ptt\\dictate.py" --learn\r\n'
         'pause\r\n')


def run(cmd: list[str], **kw):
    print("$", " ".join(map(str, cmd)), flush=True)
    subprocess.run(list(map(str, cmd)), check=True, **kw)


def python_home() -> Path:
    cfg = (ROOT / ".venv" / "pyvenv.cfg").read_text(encoding="utf-8")
    home = Path(next(l.split("=", 1)[1].strip() for l in cfg.splitlines() if l.startswith("home")))
    return home.resolve()


def copy_python(dst: Path):
    src = python_home()
    def ignore(d, names):
        rel = Path(d).relative_to(src).as_posix()
        return [n for n in names if n == "__pycache__" or (f"{rel}/{n}" if rel != "." else n) in PY_SKIP]
    shutil.copytree(src, dst, ignore=ignore)
    (dst / "Lib" / "site-packages").mkdir()


def install_packages(site: Path):
    pins = [f"{p}=={md.version(p)}" for p in PACKAGES]
    uv = shutil.which("uv") or sys.exit("uv not found on PATH")
    run([uv, "pip", "install", "--target", site, "--python", sys.executable, "--no-compile", *pins])


def build_dll() -> Path:
    """Always runs cargo (a no-op when nothing changed), so the DLL matches the current source."""
    cargo = Path.home() / ".cargo" / "bin" / "cargo.exe"
    env = {**os.environ, "RUSTFLAGS": "", "CARGO_TARGET_DIR": str(DLL_TARGET)}  # RUSTFLAGS beats .cargo's native
    run([cargo, "build", "--release", "--manifest-path", DLL_CRATE / "Cargo.toml"], env=env)
    return DLL_TARGET / "release" / "tinyasr.dll"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, default=ROOT / "dist")
    a = p.parse_args()
    version = re.search(r'^VERSION = "([^"]+)"', (APP / "dictate.py").read_text(encoding="utf-8"), re.M).group(1)
    out = a.out.resolve() / f"tinyasr-portable-{version}"
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)

    copy_python(out / "python")
    install_packages(out / "python" / "Lib" / "site-packages")

    dll = build_dll()
    (out / "bin").mkdir()
    for f in ("tinyasr.dll", "ten_vad.dll"):
        shutil.copy2(dll.parent / f, out / "bin" / f)

    cfg = json.loads((ROOT / "tinyasr-ptt.json").read_text(encoding="utf-8"))
    model = Path(cfg["model"]) if Path(cfg["model"]).is_absolute() else ROOT / cfg["model"]
    (out / "models").mkdir()
    shutil.copy2(model, out / "models" / model.name)
    cfg.update(dll="bin/tinyasr.dll", model=f"models/{model.name}", tray=True)
    (out / "tinyasr-ptt.json").write_text(json.dumps(cfg, ensure_ascii=False, indent=2) + "\n", encoding="utf-8",
                                          newline="\n")
    json.loads((out / "tinyasr-ptt.json").read_text(encoding="utf-8"))

    app = out / "engines" / "tinyasr_ptt"
    app.mkdir(parents=True)
    for f in APP.glob("*.py"):
        if not f.name.startswith("test_") and f.name not in SKIP_SCRIPTS:
            shutil.copy2(f, app / f.name)
    shutil.copytree(APP / "icons", app / "icons")

    lic = out / "LICENSES"
    lic.mkdir()
    shutil.copy2(ROOT / "vendor" / "tinyasr" / "LICENSE", lic / "tinyasr-GPL-3.0.txt")
    shutil.copy2(ROOT / "vendor" / "ten-vad" / "LICENSE", lic / "ten-vad-LICENSE.txt")
    shutil.copy2(ROOT / "vendor" / "ten-vad" / "NOTICES", lic / "ten-vad-NOTICES.txt")
    shutil.copy2(out / "python" / "LICENSE.txt", lic / "python-LICENSE.txt")

    (out / "start-tinyasr.cmd").write_bytes(START.encode("ascii"))
    (out / "learn-button.cmd").write_bytes(LEARN.encode("ascii"))

    z = shutil.make_archive(str(out), "zip", out.parent, out.name)
    size = sum(f.stat().st_size for f in out.rglob("*") if f.is_file())
    print(f"\n{out}  ({size / 2**20:.0f} MB)\n{z}  ({Path(z).stat().st_size / 2**20:.0f} MB)")


if __name__ == "__main__":
    main()
