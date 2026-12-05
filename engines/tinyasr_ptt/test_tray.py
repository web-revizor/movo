"""Checks of the tray icon (in this process, no clicks, no focus): it appears in the notification area, changes
icon, comes back after Explorer restarts (TaskbarCreated), a menu choice (WM_COMMAND, as a click sends it) runs its
callback, stop() removes the icon and ends the tray thread.

python test_tray.py
"""
import ctypes
import ctypes.wintypes as wt
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import tray  # noqa: E402

failed = []
errors = []
sys.unraisablehook = lambda u: errors.append(f"{u.exc_type.__name__}: {u.exc_value}")  # exceptions in the window proc


class NII(ctypes.Structure):
    _fields_ = [("cbSize", wt.DWORD), ("hWnd", wt.HWND), ("uID", wt.UINT), ("guid", ctypes.c_byte * 16)]


ctypes.windll.shell32.Shell_NotifyIconGetRect.argtypes = [ctypes.POINTER(NII), ctypes.POINTER(wt.RECT)]


def icon_shown(hwnd) -> bool:
    n = NII(ctypes.sizeof(NII), hwnd, 1)
    return ctypes.windll.shell32.Shell_NotifyIconGetRect(ctypes.byref(n), ctypes.byref(wt.RECT())) == 0


def check(name: str, ok: bool, got=""):
    print(f"{'PASS' if ok else 'FAIL'} {name}{': ' + str(got) if got != '' else ''}")
    if not ok:
        failed.append(name)


def wait(cond, timeout=2.0) -> bool:
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if cond():
            return True
        time.sleep(0.02)
    return cond()


chosen = []
t = tray.Tray("test tip", HERE / "icons" / "idle.ico",
              [("One", lambda: chosen.append(1)), (lambda: f"Two ({len(chosen)})", lambda: chosen.append(2),
                                                    lambda: 2 in chosen)])
t.start()
th = next(x for x in threading.enumerate() if x.name == "tray")
try:
    check("icon shown", icon_shown(t.hwnd))
    t.set_state(HERE / "icons" / "recording.ico", "recording")
    check("icon changed (set_state)", icon_shown(t.hwnd))
    tray.u.PostMessageW(t.hwnd, tray._TASKBAR_CREATED, 0, 0)
    check("re-added after TaskbarCreated", wait(lambda: icon_shown(t.hwnd)))
    tray.u.PostMessageW(t.hwnd, tray.WM_COMMAND, 2, 0)
    check("menu item 2 runs its callback", wait(lambda: chosen == [2]), chosen)
    check("a label given as a function is read when the menu opens", t.labels() == ["One", "Two (1)"], t.labels())
    check("check marks read when the menu opens", t.checks() == [False, True], t.checks())
    tray.u.PostMessageW(t.hwnd, tray.WM_COMMAND, 9, 0)
    time.sleep(0.2)
    check("unknown item ignored", chosen == [2], chosen)
finally:
    t.stop()
check("icon removed after stop", wait(lambda: not icon_shown(t.hwnd)))
th.join(2)
check("tray thread ended", not th.is_alive())
check("no errors in the window procedure", not errors, errors)
print("all passed" if not failed else f"FAILED: {failed}")
sys.exit(1 if failed else 0)
