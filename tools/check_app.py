"""Checks the dictation app as a user runs it, without input or focus: a copy of the exe in a temporary folder with its
own settings (trigger F24, which nobody presses), started, then driven through its tray menu by posted WM_COMMAND
messages (as a click sends them): icon shown, no error box, sound and microphone items switch their setting in the
file, start with Windows writes and removes this copy's value, Вийти ends the process and removes the icon; started again,
a close request from another program (WM_CLOSE to its visible window, as `taskkill` without /F sends) ends it the same
way. Reports idle memory. The temporary folder, the process and any Run value this copy wrote are removed at the end, also on failure.

python tools/check_app.py [--exe target/release/tinyasr-ptt.exe] [--model F:/.../en-ru-uk.tzf]
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import json
import shutil
import subprocess
import sys
import tempfile
import time
import winreg
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RUN_KEY, RUN_NAME = r"Software\Microsoft\Windows\CurrentVersion\Run", "tinyasr dictation"
u = ctypes.windll.user32
k = ctypes.windll.kernel32
u.FindWindowExW.argtypes = [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]
u.FindWindowExW.restype = wt.HWND
u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
fails: list[str] = []


def check(ok: bool, name: str):
    print(f"{'PASS' if ok else 'FAIL'} {name}", flush=True)
    if not ok:
        fails.append(name)


def until(f, timeout: float):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if v := f():
            return v
        time.sleep(0.05)
    return f()


def windows_of(pid: int, cls: str, title: str | None = None) -> list[int]:
    out, h = [], None
    while h := u.FindWindowExW(None, h, cls, title):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid:
            out.append(h)
    return out


class NII(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("hWnd", wt.HWND), ("uID", wt.UINT), ("guid", ctypes.c_byte * 16)]


def icon_shown(hwnd) -> bool:
    n = NII(ctypes.sizeof(NII), hwnd, 1)
    return ctypes.windll.shell32.Shell_NotifyIconGetRect(ctypes.byref(n), ctypes.byref(wt.RECT())) == 0


class PMC(ctypes.Structure):
    _fields_ = [("cb", wt.DWORD), ("faults", wt.DWORD), ("peak_ws", ctypes.c_size_t), ("ws", ctypes.c_size_t),
                ("a", ctypes.c_size_t), ("b", ctypes.c_size_t), ("c", ctypes.c_size_t), ("d", ctypes.c_size_t),
                ("pagefile", ctypes.c_size_t), ("peak_pagefile", ctypes.c_size_t), ("private", ctypes.c_size_t)]


def memory_mb(pid: int) -> tuple[float, float]:
    k.OpenProcess.restype = wt.HANDLE
    h = k.OpenProcess(0x1000 | 0x0010, False, pid)  # QUERY_LIMITED_INFORMATION | VM_READ
    m = PMC(ctypes.sizeof(PMC))
    ctypes.windll.psapi.GetProcessMemoryInfo(h, ctypes.byref(m), m.cb)
    k.CloseHandle(h)
    return m.ws / 2**20, m.private / 2**20


def run_value():
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as rk:
            return winreg.QueryValueEx(rk, RUN_NAME)[0]
    except FileNotFoundError:
        return None


def setting(folder: Path, name: str):
    return json.loads((folder / "tinyasr-ptt.json").read_text(encoding="utf-8")).get(name)


def steps(exe: Path, model: Path, folder: Path, proc: list):
    app = folder / "tinyasr-ptt.exe"
    shutil.copy2(exe, app)
    (folder / "tinyasr-ptt.json").write_text(json.dumps({"trigger": "key:135", "model": str(model)}), encoding="utf-8")
    proc.append(subprocess.Popen([str(app)]))
    pid = proc[0].pid
    tray = until(lambda: windows_of(pid, "tinyasr-ptt-tray"), 20)
    check(bool(tray), "tray window created")
    if not tray:
        return
    hwnd = tray[0]
    check(until(lambda: icon_shown(hwnd), 5), "icon in the notification area")
    time.sleep(1.0)
    check(not windows_of(pid, "#32770"), "no message box at start")
    ws, private = memory_mb(pid)
    print(f"     idle memory: working set {ws:.0f} MB, private {private:.0f} MB", flush=True)
    for item, name in ((2, "beep"), (3, "mic_only_recording")):
        seen = []
        for _ in range(2):
            before = setting(folder, name)
            u.PostMessageW(hwnd, 0x0111, item, 0)
            until(lambda: setting(folder, name) != before, 5)
            seen.append(setting(folder, name))
        check(seen == [True, False], f"menu item {item} switches {name} on, then off {seen}")
    check(setting(folder, "trigger") == "key:135" and setting(folder, "model") == str(model), "other settings kept")
    if run_value() is not None:
        print("SKIP start with Windows: already on for this user (left untouched)", flush=True)
    else:
        u.PostMessageW(hwnd, 0x0111, 4, 0)
        v = until(run_value, 5) or ""
        check(v == f'"{app}"', f"menu item 4 turns start with Windows on for this copy ({v})")
        u.PostMessageW(hwnd, 0x0111, 4, 0)
        check(until(lambda: run_value() is None, 5), "menu item 4 again turns it off")
    time.sleep(0.3)
    check(not windows_of(pid, "#32770"), "no message box from the menu")
    u.PostMessageW(hwnd, 0x0111, 5, 0)
    try:
        proc[0].wait(10)
        check(proc[0].returncode == 0, f"Вийти ends the process (exit {proc[0].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "Вийти ends the process")
    check(not icon_shown(hwnd), "icon removed")
    proc.append(subprocess.Popen([str(app)]))
    pid = proc[1].pid
    tray = until(lambda: windows_of(pid, "tinyasr-ptt-tray"), 20)
    target = until(lambda: windows_of(pid, "Winit Thread Event Target"), 20)
    check(bool(tray and target), "started again")
    if not (tray and target):
        return
    check(until(lambda: icon_shown(tray[0]), 5), "icon in the notification area again")
    u.PostMessageW(target[0], 0x0010, 0, 0)  # WM_CLOSE
    try:
        proc[1].wait(10)
        check(proc[1].returncode == 0, f"a close request ends the process (exit {proc[1].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "a close request ends the process")
    check(not icon_shown(tray[0]), "icon removed")


def main():
    with open(ROOT / "tinyasr-ptt.json", encoding="utf-8") as f:
        default_model = json.load(f).get("model", "")
    p = argparse.ArgumentParser()
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "tinyasr-ptt.exe")
    p.add_argument("--model", type=Path, default=Path(default_model))
    a = p.parse_args()
    folder = Path(tempfile.mkdtemp(prefix="tinyasr-app-check-"))
    proc: list = []
    try:
        steps(a.exe.resolve(), a.model.resolve(), folder, proc)
    finally:
        for pr in proc:
            if pr.poll() is None:
                pr.kill()
                pr.wait(5)
        v = run_value()
        if v is not None and str(folder) in v:  # only a value this copy wrote
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as rk:
                winreg.DeleteValue(rk, RUN_NAME)
            print("removed this copy's Run value", flush=True)
        shutil.rmtree(folder, ignore_errors=True)
        print(f"removed {folder}" if not folder.exists() else f"could not remove {folder}", flush=True)
    print("all passed" if not fails else f"FAILED: {fails}")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
