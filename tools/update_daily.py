r"""Puts a new build into the daily copy: quits the running daily copy the way Вийти does (WM_COMMAND to its tray
window), waits for it to end, copies movo.exe and movo-cli.exe over, starts it again. A movo-cli.exe an agent runs now
is put aside as movo-cli.exe.old (removed by the next run): the agent has the new one after it connects again.
Then watches the exe for 15 s: an update downloaded earlier is applied at the start and replaces the build (exit 1).

python tools/update_daily.py [--exe target/release/movo.exe] [--dest <folder>] [--stale-ok]

Refuses an exe older than any file under crates/, translations/, vendor/ or Cargo.toml / Cargo.lock (build first).

The daily copy is the one installed by Setup.exe (%LocalAppData%\movo\current; --dest names another).
Touches only the daily copy's programs, and adds what it is missing of the paragraph model (models/tinypar.tpar), the
speaker models (models/segmentation.onnx, models/embedding.onnx) and their libraries (sherpa-onnx-c-api.dll,
onnxruntime.dll, replaced when their size differs); settings and other models stay; stops nothing else. Fails if the copy does not quit in
10 s (then it is left running and the exe is not replaced).
Run it directly, never under guarded-run.ps1: the guard ends its whole process tree, the started copy included.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import gzip
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from make_portable import DIARIZE, DLLS, SPEAKER_MODELS  # noqa: E402  what a release ships beside the exe

ROOT = Path(__file__).resolve().parent.parent
u = ctypes.windll.user32
k = ctypes.windll.kernel32
u.FindWindowExW.argtypes = [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]
u.FindWindowExW.restype = wt.HWND
u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
k.OpenProcess.restype = wt.HANDLE
k.QueryFullProcessImageNameW.argtypes = [wt.HANDLE, wt.DWORD, wt.LPWSTR, ctypes.POINTER(wt.DWORD)]
QUIT_ITEM = 3  # tray menu: Налаштування… / Змінити кнопку… / Вийти


def exe_of(pid: int) -> str:
    h = k.OpenProcess(0x1000, False, pid)  # QUERY_LIMITED_INFORMATION
    if not h:
        return ""
    buf = ctypes.create_unicode_buffer(1024)
    n = wt.DWORD(1024)
    ok = k.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(n))
    k.CloseHandle(h)
    return buf.value if ok else ""


def daily_trays(app: Path) -> list[tuple[int, int]]:
    out, h = [], None
    while h := u.FindWindowExW(None, h, "movo-tray", None):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if Path(exe_of(p.value) or "nul").resolve() == app.resolve():
            out.append((h, p.value))
    return out


PARA_GZ = ROOT / "vendor" / "tinyasr" / "models" / "tinypar.tpar.gz"


def sources_missing(exe_dir: Path) -> list[str]:
    """What add_missing would need and is not there (checked before the daily copy is quit)."""
    need = [exe_dir / n for n in (*DLLS, "movo-cli.exe")] + [DIARIZE / s for s in SPEAKER_MODELS.values()] + [PARA_GZ]
    return [str(p) for p in need if not p.is_file()]


def add_missing(exe_dir: Path, dest: Path) -> list[Path]:
    """The paragraph model, the speaker models and their libraries the copy in `dest` lacks (libraries also when
    their size differs); without the speaker ones every other voice of a record is one «Вони». Returns what it wrote."""
    added = []
    for name in DLLS:
        src, dst = exe_dir / name, dest / name
        if not dst.exists() or dst.stat().st_size != src.stat().st_size:
            shutil.copy2(src, dst)
            added.append(dst)
    models = dest / "models"
    if models.is_dir():
        para = models / "tinypar.tpar"
        if not para.exists():
            with gzip.open(PARA_GZ, "rb") as f, open(para, "wb") as o:
                shutil.copyfileobj(f, o)
            added.append(para)
        for shipped, src in SPEAKER_MODELS.items():
            if not (models / shipped).exists():
                shutil.copy2(DIARIZE / src, models / shipped)
                added.append(models / shipped)
    return added


def put_cli(exe_dir: Path, dest: Path) -> None:
    """A running exe cannot be written over, but it can be renamed."""
    new, old = dest / "movo-cli.exe", dest / "movo-cli.exe.old"
    try:
        old.unlink(missing_ok=True)
        if new.exists():
            new.replace(old)
    except PermissionError:
        sys.exit(f"{new} was not replaced: agents run both it and {old.name}; end them and run this again")
    shutil.copy2(exe_dir / "movo-cli.exe", new)
    try:
        old.unlink(missing_ok=True)
    except PermissionError:
        print(f"an agent still runs the earlier movo-cli ({old.name})")


SOURCES = ("crates", "translations", "vendor", "Cargo.toml", "Cargo.lock")
# what an exe is not built from: cargo leaves it as it is when only these change
NOT_IN = {
    "movo.exe": ("crates/cli/",),
    "movo-cli.exe": (*(f"crates/{c}/" for c in ("app", "catalog", "input", "pill", "settings-window", "window-place")),
                     "translations/en/LC_MESSAGES/settings-window.po"),
}


def newer_sources(exe: Path) -> list[Path]:
    """Source files changed after `exe` was built (a stale build would go in unnoticed)."""
    built = exe.stat().st_mtime
    found = []
    for top in SOURCES:
        p = ROOT / top
        files = [p] if p.is_file() else (f for f in p.rglob("*") if f.is_file() and "target" not in f.parts)
        found += [f for f in files if f.stat().st_mtime > built]
    other = NOT_IN[exe.name]
    return [f for f in found if not f.relative_to(ROOT).as_posix().startswith(other)]


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "movo.exe")
    a.add_argument("--dest", type=Path, default=Path(os.environ["LOCALAPPDATA"]) / "movo" / "current")
    a.add_argument("--stale-ok", action="store_true", help="put in a build older than the sources")
    args = a.parse_args()
    app = args.dest / "movo.exe"
    if missing := sources_missing(args.exe.parent):
        sys.exit("missing, nothing replaced: " + ", ".join(missing))
    for exe in (args.exe, args.exe.with_name("movo-cli.exe")):
        if not args.stale_ok and (newer := newer_sources(exe)):
            names = ", ".join(str(f.relative_to(ROOT)) for f in newer[:5]) + (" …" if len(newer) > 5 else "")
            sys.exit(f"{exe.name} is older than the sources ({names}); build it first "
                     "(pwsh -NoProfile -File tools/build-low.ps1 cargo build --release -p movo -p movo-cli); nothing replaced")
    for hwnd, pid in daily_trays(app):
        u.PostMessageW(hwnd, 0x0111, QUIT_ITEM, 0)
        end = time.monotonic() + 10
        while daily_trays(app) and time.monotonic() < end:
            time.sleep(0.2)
        if daily_trays(app):
            sys.exit(f"the daily copy (pid {pid}) did not quit; nothing replaced")
        print(f"quit the daily copy (pid {pid})")
    time.sleep(0.5)  # the exe file is released a moment after the process ends
    shutil.copy2(args.exe, app)
    for p in add_missing(args.exe.parent, args.dest):
        print(f"added {p}")
    cli_error = None
    try:
        put_cli(args.exe.parent, args.dest)
    except SystemExit as e:
        cli_error = e  # the program is started again all the same
    subprocess.Popen([str(app)], cwd=str(args.dest), creationflags=0x00000008)  # DETACHED_PROCESS
    time.sleep(3)
    running = daily_trays(app)
    print(f"started {app} (pid {running[0][1]})" if running else "started, but no tray window yet")
    # an update downloaded earlier is applied at the start and puts the release exe over this build
    end = time.monotonic() + 15
    while time.monotonic() < end:
        if not app.is_file() or app.read_bytes() != args.exe.read_bytes():
            sys.exit(f"{app} was replaced right after the start (an update downloaded earlier was applied); "
                     "run this again to put the build back")
        time.sleep(1)
    if cli_error:
        raise cli_error
    sys.exit(0 if running else 1)


if __name__ == "__main__":
    main()
