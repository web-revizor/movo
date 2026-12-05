"""Checks the portable build as it will be used: the zip is unpacked into a fresh folder under %TEMP% (another drive
than this repo's), then

1. portable_probe.py with the portable python -I: every import, Tk and tinyasr load from that folder only (fails on
   any module or DLL from this repo or the Python it was made from; DLLs Windows or drivers inject are listed),
2. dictate.py --wav on a sample: text within check_wav.MAX_WER of the saved text,
3. start-tinyasr.cmd: the tray icon of that process appears; a second start (--learn) exits with "already running";
   the record sound and mic-only-while-recording are off and their tray items switch them on and off in the
   settings; the start-with-Windows item writes this folder's command to the current user's Run key and removes it
   again (skipped, untouched, if that value already exists); "Вийти" ends the process and removes the icon (menu
   items sent as WM_COMMAND, as a click sends them).

.venv/Scripts/python.exe -X utf8 tools/check_portable.py [--zip dist/tinyasr-portable-<version>.zip]

Step 3 needs no other dictation running (one at a time); if one is, it is reported as not verified. The folder and
the started process are removed at the end, also after a failure.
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
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_wav import EXPECTED, MAX_WER, key  # noqa: E402
from compare_wav import ROOT, wer, words  # noqa: E402
from make_portable import python_home  # noqa: E402

u = ctypes.windll.user32
k = ctypes.windll.kernel32
u.FindWindowExW.argtypes = [wt.HWND, wt.HWND, wt.LPCWSTR, wt.LPCWSTR]
u.FindWindowW.argtypes = [wt.LPCWSTR, wt.LPCWSTR]
u.FindWindowW.restype = wt.HWND
u.FindWindowExW.restype = wt.HWND
u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
u.PostMessageW.argtypes = [wt.HWND, wt.UINT, wt.WPARAM, wt.LPARAM]
k.OpenProcess.restype = wt.HANDLE
k.QueryFullProcessImageNameW.argtypes = [wt.HANDLE, wt.DWORD, wt.LPWSTR, ctypes.POINTER(wt.DWORD)]
k.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
k.CloseHandle.argtypes = [wt.HANDLE]
k.OpenMutexW.restype = wt.HANDLE
SAMPLE = ("samples/tg-crop-12-32.wav", {"gain": "off"})
TRAY_CLASS = "tinyasr-ptt-tray"
RUN_KEY, RUN_NAME = r"Software\Microsoft\Windows\CurrentVersion\Run", "tinyasr dictation"  # as in autostart.py
MUTEX = "Local\\tinyasr-ptt"
fails, skipped = [], []


def check(ok: bool, what: str):
    print(("PASS " if ok else "FAIL ") + what, flush=True)
    if not ok:
        fails.append(what)


def skip(what: str):
    print("SKIP " + what, flush=True)
    skipped.append(what)


def image_of(pid: int) -> str:
    h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return ""
    buf, n = ctypes.create_unicode_buffer(1024), wt.DWORD(1024)
    k.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(n))
    k.CloseHandle(h)
    return buf.value


def tray_windows_under(folder: Path) -> list[tuple[int, int]]:
    """(hwnd, pid) of tray windows whose process runs from folder."""
    found, h = [], None
    while h := u.FindWindowExW(None, h, TRAY_CLASS, None):
        pid = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(pid))
        if Path(image_of(pid.value) or "/").resolve().is_relative_to(folder):
            found.append((h, pid.value))
    return found


def icon_shown(hwnd) -> bool:
    class NII(ctypes.Structure):
        _fields_ = [("cbSize", wt.DWORD), ("hWnd", wt.HWND), ("uID", wt.UINT), ("guid", ctypes.c_byte * 16)]
    n = NII(ctypes.sizeof(NII), hwnd, 1)
    return ctypes.windll.shell32.Shell_NotifyIconGetRect(ctypes.byref(n), ctypes.byref(wt.RECT())) == 0


def until(cond, timeout: float):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if r := cond():
            return r
        time.sleep(0.1)
    return cond()


def kill(pid: int):
    h = k.OpenProcess(0x0001 | 0x00100000, False, pid)  # PROCESS_TERMINATE | SYNCHRONIZE
    if h:
        k.TerminateProcess(h, 1)
        k.WaitForSingleObject(h, 5000)
        k.CloseHandle(h)


def exited(pid: int, timeout_s: float) -> bool:
    h = k.OpenProcess(0x00100000, False, pid)  # SYNCHRONIZE
    if not h:
        return True
    r = k.WaitForSingleObject(h, int(timeout_s * 1000))
    k.CloseHandle(h)
    return r == 0


def steps(zip_path: Path, tmp: Path, started: list[int]):
    with zipfile.ZipFile(zip_path) as z:
        z.extractall(tmp)
    root = next(tmp.iterdir())
    py = root / "python" / "python.exe"
    print(f"{zip_path.name} → {root}", flush=True)

    # 1. nothing loaded from outside the folder
    out = subprocess.run([py, "-I", "-X", "utf8", ROOT / "tools" / "portable_probe.py", root], capture_output=True,
                         text=True, encoding="utf-8", timeout=120)
    check(out.returncode == 0, f"imports, Tk and tinyasr load (exit {out.returncode}) {out.stderr[-300:]}")
    if out.returncode == 0:
        r = json.loads(out.stdout.strip().splitlines()[-1])
        ours = [ROOT.resolve(), python_home()]
        bad = [f for f in r["modules"] + r["dlls"] if any(Path(f).resolve().is_relative_to(o) for o in ours)]
        check(not r["modules"], f"no Python module from outside the folder {r['modules']}")
        check(not bad, f"nothing from this repo or its Python {bad}")
        print(f"     DLLs from outside (Windows, drivers): {len(r['dlls'])}", flush=True)

    # 2. recognition from the folder
    wav, opts = SAMPLE
    args = [py, "-I", "-X", "utf8", root / "engines" / "tinyasr_ptt" / "dictate.py", "--wav", ROOT / wav]
    for n, v in opts.items():
        args += [f"--{n}", v]
    out = subprocess.run(args, capture_output=True, text=True, encoding="utf-8", timeout=120)
    lines = [l for l in out.stdout.splitlines() if l.strip()]
    i = next((n for n, l in enumerate(lines) if l.startswith("audio=")), None)
    text = lines[i + 1] if i is not None and i + 1 < len(lines) else ""
    saved = json.loads(EXPECTED.read_text(encoding="utf-8"))[key(wav, opts)]
    e = wer(words(saved), words(text))
    check(out.returncode == 0 and e <= MAX_WER, f"--wav {wav}: WER {e:.0%} vs saved (max {MAX_WER:.0%})")

    # 3. tray, one at a time, exit from the menu
    m = k.OpenMutexW(0x00100000, False, MUTEX)
    if m:
        k.CloseHandle(m)
        skip("tray start / second start / exit: another dictation is running (close it to check)")
        return
    subprocess.run(["cmd", "/c", root / "start-tinyasr.cmd"], timeout=30)
    found = until(lambda: tray_windows_under(root), 30)
    check(bool(found), "start-tinyasr.cmd: tray window of the portable process")
    if not found:
        return
    hwnd, pid = found[0]
    started.append(pid)
    check(until(lambda: icon_shown(hwnd), 5), "icon in the notification area")
    check(image_of(pid).lower().endswith("pythonw.exe"), f"runs without a console ({Path(image_of(pid)).name})")
    out = subprocess.run([py, "-I", "-X", "utf8", root / "engines" / "tinyasr_ptt" / "dictate.py", "--learn"],
                         capture_output=True, text=True, encoding="utf-8", timeout=30)
    check(out.returncode == 1 and "вже запущене" in out.stderr, f"second start refused: {out.stderr.strip()[:80]}")
    # menu (WM_COMMAND = 0x0111): 1 Змінити кнопку…, 2 Звук запису, 3 Мікрофон лише під час запису,
    # 4 Запускати з Windows, 5 Вийти
    settings = root / "tinyasr-ptt.json"

    def setting(name):
        return json.loads(settings.read_text(encoding="utf-8"))[name]

    for item, name in ((2, "beep"), (3, "mic_only_recording")):
        first, seen = setting(name), []
        check(first is False, f"{name} off by default")
        for _ in range(2):
            u.PostMessageW(hwnd, 0x0111, item, 0)
            until(lambda: setting(name) != (seen[-1] if seen else first), 5)
            seen.append(setting(name))
        check(seen == [True, False], f"menu item {item} switches {name} on, then off, saved in the settings {seen}")

    def run_value():
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY) as rk:
                return winreg.QueryValueEx(rk, RUN_NAME)[0]
        except FileNotFoundError:
            return None

    if run_value() is not None:
        skip("autostart item: start with Windows is already on for this user (left untouched)")
    else:
        try:
            u.PostMessageW(hwnd, 0x0111, 4, 0)
            v = until(run_value, 5) or ""
            check(str(root / "python" / "pythonw.exe") in v and str(root / "engines") in v,
                  f"menu item 4 turns start with Windows on for this folder ({v[:90]})")
            u.PostMessageW(hwnd, 0x0111, 4, 0)
            check(until(lambda: run_value() is None, 5), "menu item 4 again turns it off")
        finally:
            if run_value() is not None and str(root) in run_value():
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_KEY, 0, winreg.KEY_SET_VALUE) as rk:
                    winreg.DeleteValue(rk, RUN_NAME)
    time.sleep(0.5)
    box = u.FindWindowW("#32770", "tinyasr dictation")  # windowless errors show as a message box with this title
    check(not box, "no error message box from the menu actions")
    if box:
        u.PostMessageW(box, 0x0010, 0, 0)  # WM_CLOSE
    u.PostMessageW(hwnd, 0x0111, 5, 0)
    check(exited(pid, 10), "Вийти ends the process")
    check(not icon_shown(hwnd), "icon removed")


def main():
    zips = sorted((ROOT / "dist").glob("tinyasr-portable-*.zip"), key=lambda p: p.stat().st_mtime)
    p = argparse.ArgumentParser()
    p.add_argument("--zip", type=Path, default=zips[-1] if zips else None)
    a = p.parse_args()
    if not a.zip:
        sys.exit("no dist/tinyasr-portable-*.zip: run tools/make_portable.py first")
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-portable-check-"))
    started: list[int] = []
    try:
        steps(a.zip, tmp, started)
    finally:
        for pid in started:
            if not exited(pid, 0):
                kill(pid)
        shutil.rmtree(tmp, ignore_errors=True)
        print(f"removed {tmp}" if not tmp.exists() else f"could not remove {tmp}", flush=True)
        print(("all passed" if not fails else f"FAILED: {fails}") + (f"; not verified: {skipped}" if skipped else ""))
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
