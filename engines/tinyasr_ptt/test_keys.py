"""Checks of keys.send_paste(): it injects Ctrl down, V down, V up, Ctrl up, and not before every modifier is
released. A low-level keyboard hook records and swallows the injected keys, so the checks need no focus and nothing
reaches the focused window. Held modifiers are faked (keys._async), the real keyboard is not read.

python test_keys.py
"""
import ctypes
import ctypes.wintypes as wt
import sys
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import keys  # noqa: E402

u = ctypes.windll.user32
k = ctypes.windll.kernel32
LLKHF_INJECTED = 0x10
WANT = [(0xA2, 0x100), (0x56, 0x100), (0x56, 0x101), (0xA2, 0x101)]  # the hook reports VK_CONTROL as VK_LCONTROL
HOLD_S = 0.3
seen: list[tuple[int, int, float]] = []
failed = []


class KB(ctypes.Structure):
    _fields_ = [("vk", wt.DWORD), ("scan", wt.DWORD), ("flags", wt.DWORD), ("time", wt.DWORD), ("extra", ctypes.c_size_t)]


PROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, wt.WPARAM, wt.LPARAM)
u.CallNextHookEx.argtypes = [ctypes.c_void_p, ctypes.c_int, wt.WPARAM, wt.LPARAM]
u.CallNextHookEx.restype = ctypes.c_ssize_t
u.SetWindowsHookExW.argtypes = [ctypes.c_int, PROC, wt.HINSTANCE, wt.DWORD]
u.SetWindowsHookExW.restype = ctypes.c_void_p


@PROC
def hook(code, wparam, lparam):
    kb = ctypes.cast(lparam, ctypes.POINTER(KB)).contents
    if code == 0 and kb.flags & LLKHF_INJECTED:
        seen.append((kb.vk, wparam, time.monotonic()))
        return 1  # swallow: nothing reaches the focused window
    return u.CallNextHookEx(None, code, wparam, lparam)


def check(name: str, ok: bool, got):
    print(f"{'PASS' if ok else 'FAIL'} {name}: {got}")
    if not ok:
        failed.append(name)


def paste_with(held_until: float) -> tuple[list, float]:
    """send_paste() with a modifier faked as held until held_until (monotonic); returns keys seen and the call time."""
    real = keys._async
    keys._async = lambda vk: -32768 if time.monotonic() < held_until and vk == 0x12 else 0  # Alt
    seen.clear()
    t0 = time.monotonic()
    try:
        keys.send_paste()
    finally:
        keys._async = real
    time.sleep(0.2)
    return list(seen), t0


tid = []


def loop():
    tid.append(k.GetCurrentThreadId())
    h = u.SetWindowsHookExW(13, hook, None, 0)
    msg = wt.MSG()
    while u.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
        pass
    u.UnhookWindowsHookEx(ctypes.c_void_p(h))


t = threading.Thread(target=loop)
t.start()
time.sleep(0.3)
try:
    got, _ = paste_with(0)
    check("Ctrl+V sequence", [(v, w) for v, w, _ in got] == WANT, [(hex(v), hex(w)) for v, w, _ in got])
    now = time.monotonic()
    got, t0 = paste_with(now + HOLD_S)
    delay = got[0][2] - t0 if got else None
    check(f"waits while Alt is held ({HOLD_S}s)", delay is not None and delay >= HOLD_S - 0.02
          and [(v, w) for v, w, _ in got] == WANT, f"first key after {delay if delay is None else round(delay, 3)}s")
finally:
    u.PostThreadMessageW(tid[0], 0x12, 0, 0)
    t.join()
print("all passed" if not failed else f"FAILED: {failed}")
sys.exit(1 if failed else 0)
