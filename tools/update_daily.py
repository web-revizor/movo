"""Puts a new build into the daily copy: quits the running daily copy the way Вийти does (WM_COMMAND to its tray
window), waits for it to end, copies the exe over, starts it again.

python tools/update_daily.py [--exe target/release/tinyasr-ptt.exe] [--dest <folder>]

The daily copy is the one installed by Setup.exe (%LocalAppData%\tinyasr-ptt\current; --dest names another).
Touches only the daily copy's exe, and adds the paragraph model (models/tinypar.tpar) when it is missing (settings
and other models stay); stops nothing else. Fails if the copy does not quit in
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
    while h := u.FindWindowExW(None, h, "tinyasr-ptt-tray", None):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if Path(exe_of(p.value) or "nul").resolve() == app.resolve():
            out.append((h, p.value))
    return out


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "tinyasr-ptt.exe")
    a.add_argument("--dest", type=Path, default=Path(os.environ["LOCALAPPDATA"]) / "tinyasr-ptt" / "current")
    args = a.parse_args()
    app = args.dest / "tinyasr-ptt.exe"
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
    para = args.dest / "models" / "tinypar.tpar"
    if (args.dest / "models").is_dir() and not para.exists():
        with gzip.open(ROOT / "vendor" / "tinyasr" / "models" / "tinypar.tpar.gz", "rb") as f, open(para, "wb") as o:
            shutil.copyfileobj(f, o)
        print(f"added {para}")
    subprocess.Popen([str(app)], cwd=str(args.dest), creationflags=0x00000008)  # DETACHED_PROCESS
    time.sleep(3)
    running = daily_trays(app)
    print(f"started {app} (pid {running[0][1]})" if running else "started, but no tray window yet")
    sys.exit(0 if running else 1)


if __name__ == "__main__":
    main()
