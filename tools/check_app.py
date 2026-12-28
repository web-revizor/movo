"""Checks the dictation app as a user runs it, without input or focus: a copy of the exe in a temporary folder with its
own settings (trigger F24, which nobody presses), started, then driven through its tray menu by posted WM_COMMAND
messages (as a click sends them; windows open without taking the focus): icon shown, no error box, a click on the start notice opens the settings window, Налаштування… opens
one settings window and its ✕ closes only it, opened again it is where it was, Змінити кнопку… opens it listening and closing it then keeps the app
running, Вийти ends the process and removes the icon; started again, a close request from another program (WM_CLOSE to
its visible window, as `taskkill` without /F sends) ends it the same way; started with no button, the settings window
opens by itself (and this version counts as seen); started with settings of an older version, «Що нового» opens by
itself and the version is marked seen. Reports idle memory. The temporary folder, the process and any Run value this copy wrote are removed at the end, also on failure.

python tools/check_app.py [--exe target/release/movo.exe] [--model F:/.../en-ru-uk.tzf]
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import winreg
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# the same in every language: the checks below find the window, the language is checked by
# crates/settings-window/examples/show.rs --check --lang en
SETTINGS_TITLE = "Movo"
VERSION = next(line.split('"')[1] for line in (ROOT / "crates" / "app" / "Cargo.toml").read_text(encoding="utf-8").splitlines()
               if line.startswith("version = "))


def windows_title() -> str:
    """The settings window's title."""
    return SETTINGS_TITLE


RUN_KEY, RUN_NAME = r"Software\Microsoft\Windows\CurrentVersion\Run", "Movo"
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
    return json.loads((folder / "movo.json").read_text(encoding="utf-8")).get(name)


def steps(exe: Path, model: Path, folder: Path, proc: list):
    app = folder / "movo.exe"
    quiet = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "MOVO_SEPARATE": "1"}  # windows open without taking the focus
    shutil.copy2(exe, app)
    # this version already seen: a file without it is one from 1.0.0, which opens «Що нового» (checked further down)
    (folder / "movo.json").write_text(json.dumps({"trigger": "key:135", "model": str(model), "ui_language": "uk",
                                                  "last_seen_version": VERSION}), encoding="utf-8")
    proc.append(subprocess.Popen([str(app)], env=quiet))
    pid = proc[0].pid
    tray = until(lambda: windows_of(pid, "movo-tray"), 20)
    check(bool(tray), "tray window created")
    if not tray:
        return
    hwnd = tray[0]
    check(until(lambda: icon_shown(hwnd), 5), "icon in the notification area")
    time.sleep(1.0)
    check(not windows_of(pid, "#32770"), "no message box at start")
    ws, private = memory_mb(pid)
    print(f"     idle memory: working set {ws:.0f} MB, private {private:.0f} MB", flush=True)
    settings = lambda: windows_of(pid, "Window Class", SETTINGS_TITLE)
    u.PostMessageW(hwnd, 0x8001, 0, 0x0405)  # NIN_BALLOONUSERCLICK, as Windows tells of a click on a notice
    check(bool(until(settings, 5)), "a click on «Диктування запущено» opens the window")
    if settings():
        u.PostMessageW(settings()[0], 0x0010, 0, 0)
        until(lambda: not settings(), 5)
    u.PostMessageW(hwnd, 0x0111, 1, 0)
    check(bool(until(settings, 5)), "menu item 1 opens the settings window")
    if settings():
        # the taskbar button shows the window's big icon (WM_GETICON ICON_BIG); without one Windows draws a blank one
        u.SendMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
        u.SendMessageW.restype = ctypes.c_ssize_t
        check(bool(until(lambda: u.SendMessageW(settings()[0], 0x007F, 1, 0), 2)), "the settings window has a taskbar icon")
    u.PostMessageW(hwnd, 0x0111, 1, 0)
    time.sleep(0.5)
    check(len(settings()) == 1, "chosen again: still one window")
    rect = lambda: (lambda r: (u.GetWindowRect(settings()[0], ctypes.byref(r)), (r.left, r.top, r.right, r.bottom))[1])(wt.RECT())
    u.SetWindowPos(settings()[0], None, 90, 70, 1100, 700, 0x0014)  # no activation, the order of windows kept
    time.sleep(0.5)
    moved = rect()
    u.PostMessageW(settings()[0], 0x0010, 0, 0)  # WM_CLOSE, as its ✕ does
    check(until(lambda: not settings(), 5), "its ✕ closes it")
    u.PostMessageW(hwnd, 0x0111, 1, 0)
    until(settings, 5)
    time.sleep(0.5)
    again = rect() if settings() else None
    check(again is not None and all(abs(a - b) <= 2 for a, b in zip(moved, again)), f"opened again where it was closed: {moved}, {again}")
    u.PostMessageW(settings()[0], 0x0010, 0, 0)
    until(lambda: not settings(), 5)
    check(proc[0].poll() is None, "the app keeps running")
    u.PostMessageW(hwnd, 0x0111, 10, 0)
    check(bool(until(settings, 5)), "«Відкрити Movo» opens the window")
    if settings():
        u.PostMessageW(settings()[0], 0x0010, 0, 0)
        until(lambda: not settings(), 5)
    u.PostMessageW(hwnd, 0x0111, 2, 0)
    check(bool(until(settings, 5)), "menu item 2 opens it for a new button")
    u.PostMessageW(settings()[0], 0x0010, 0, 0)
    check(until(lambda: not settings(), 5) and proc[0].poll() is None, "closed while listening: the app keeps running")
    check(setting(folder, "trigger") == "key:135" and setting(folder, "model") == str(model), "settings untouched")
    check(not setting(folder, "remember_dictations") and setting(folder, "music") in (None, "keep"), "remembering dictations and changing the music are off")
    for on in (True, False):
        u.PostMessageW(hwnd, 0x0111, 14, 0)
        check(until(lambda: setting(folder, "emoji") is on, 5), f"the menu switches emoji {'on' if on else 'off'}")
    for on in (True, False):
        u.PostMessageW(hwnd, 0x0111, 15, 0)
        check(until(lambda: setting(folder, "remember_dictations") is on, 5), f"the menu switches remembering dictations {'on' if on else 'off'}")
    time.sleep(0.3)
    check(not windows_of(pid, "#32770"), "no message box from the menu")
    u.PostMessageW(hwnd, 0x0111, 3, 0)
    try:
        proc[0].wait(10)
        check(proc[0].returncode == 0, f"Вийти ends the process (exit {proc[0].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "Вийти ends the process")
    check(not icon_shown(hwnd), "icon removed")
    proc.append(subprocess.Popen([str(app)], env=quiet))
    pid = proc[1].pid
    tray = until(lambda: windows_of(pid, "movo-tray"), 20)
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
    (folder / "movo.json").write_text(json.dumps({"model": str(model), "ui_language": "en"}), encoding="utf-8")
    proc.append(subprocess.Popen([str(app)], env=quiet))
    pid = proc[2].pid
    check(bool(until(lambda: windows_of(pid, "Window Class", SETTINGS_TITLE), 20)), "no button yet, English chosen: the settings window opens by itself")
    tray = windows_of(pid, "movo-tray")
    if tray:
        u.PostMessageW(tray[0], 0x0111, 3, 0)
    try:
        proc[2].wait(10)
        check(proc[2].returncode == 0, f"Вийти ends it with the window open (exit {proc[2].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "Вийти ends it with the window open")
    check(setting(folder, "last_seen_version") == VERSION, "a fresh install marks this version seen without «Що нового»")
    # settings of an older version: the first start of this one shows what changed
    (folder / "movo.json").write_text(json.dumps({"trigger": "key:135", "model": str(model), "ui_language": "en",
                                                  "last_seen_version": "0.9.0"}), encoding="utf-8")
    proc.append(subprocess.Popen([str(app)], env=quiet))
    pid = proc[3].pid
    check(bool(until(lambda: windows_of(pid, "Window Class", SETTINGS_TITLE), 20)), "after an update «Що нового» opens by itself")
    check(bool(until(lambda: setting(folder, "last_seen_version") == VERSION, 5)), "and the version is marked seen")
    check(setting(folder, "look") == "windows", "whoever updates keeps the look as Windows")
    tray = windows_of(pid, "movo-tray")
    if tray:
        u.PostMessageW(tray[0], 0x0111, 3, 0)
    try:
        proc[3].wait(10)
        check(proc[3].returncode == 0, f"Вийти ends it with «Що нового» open (exit {proc[3].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "Вийти ends it with «Що нового» open")


def main():
    with open(ROOT / "movo.json", encoding="utf-8") as f:
        default_model = json.load(f).get("model", "")
    p = argparse.ArgumentParser()
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "movo.exe")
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
