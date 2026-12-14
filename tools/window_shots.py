"""The settings window grabbed off screen with its system title bar and border, for tools/window_record.py (the promo's
frame around each recorded frame). The READMEs' screenshots come from tools/screen_shots.py instead.

python -X utf8 tools/window_shots.py --out DIR [--lang uk|en] [--exe target/release/examples/show.exe] [--pages all]

By default only the states the READMEs show are saved (README_PAGES); --pages all (or a comma-separated list) for
the others, such as button-learning, microphone and system.

Runs the settings window example in its check mode (off screen, never active, sample values: no real data) and, each
time it saves a page, grabs the whole window with PrintWindow (the frame included, which the example's own snapshot
lacks) into DIR/<page>.png. The window is off screen, so nothing shows on the user's desktop and no focus moves.
Needs Pillow. The client area comes from the example's own snapshot (the software renderer leaves it blank in PrintWindow), pasted into the grabbed frame.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import os
import struct
import subprocess
import tempfile
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
README_PAGES = ("button", "text", "pill")  # the states the READMEs show
u, g = ctypes.windll.user32, ctypes.windll.gdi32
u.GetWindowRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
u.GetWindowDC.argtypes = [wt.HWND]
u.GetWindowDC.restype = wt.HDC
u.ReleaseDC.argtypes = [wt.HWND, wt.HDC]
u.PrintWindow.argtypes = [wt.HWND, wt.HDC, wt.UINT]
g.CreateCompatibleDC.argtypes = [wt.HDC]
g.CreateCompatibleDC.restype = wt.HDC
g.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
g.CreateCompatibleBitmap.restype = wt.HBITMAP
g.SelectObject.argtypes = [wt.HDC, wt.HGDIOBJ]
g.SelectObject.restype = wt.HGDIOBJ
g.DeleteObject.argtypes = [wt.HGDIOBJ]
g.DeleteDC.argtypes = [wt.HDC]
g.GetDIBits.argtypes = [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
u.GetClientRect.argtypes = [wt.HWND, ctypes.POINTER(wt.RECT)]
u.ClientToScreen.argtypes = [wt.HWND, ctypes.POINTER(wt.POINT)]
u.EnumWindows.argtypes = [ctypes.c_void_p, wt.LPARAM]
u.IsWindowVisible.argtypes = [wt.HWND]
u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]


class BMI(ctypes.Structure):
    _fields_ = [("size", wt.DWORD), ("w", wt.LONG), ("h", wt.LONG), ("planes", wt.WORD), ("bits", wt.WORD),
                ("comp", wt.DWORD), ("img", wt.DWORD), ("xp", wt.LONG), ("yp", wt.LONG), ("used", wt.DWORD), ("imp", wt.DWORD)]


def windows_of(pid: int) -> list[int]:
    out = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(h, _):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and u.IsWindowVisible(h):
            r = wt.RECT()
            u.GetWindowRect(h, ctypes.byref(r))
            if r.right - r.left > 300:
                out.append(h)
        return True

    u.EnumWindows(cb, 0)
    return out


def client_box(h: int) -> tuple[int, int, int, int]:
    """The client area inside the grabbed window picture: x, y, width, height."""
    r, c, pt = wt.RECT(), wt.RECT(), wt.POINT(0, 0)
    u.GetWindowRect(h, ctypes.byref(r))
    u.GetClientRect(h, ctypes.byref(c))
    u.ClientToScreen(h, ctypes.byref(pt))
    return pt.x - r.left, pt.y - r.top, c.right, c.bottom


def content_of(rgba: Path) -> Image.Image:
    """The example's own snapshot of the page (width, height as u32 LE, then RGBA rows)."""
    data = rgba.read_bytes()
    w, hh = struct.unpack("<II", data[:8])
    return Image.frombuffer("RGBA", (w, hh), data[8:], "raw", "RGBA", 0, 1).convert("RGB")


def grab(h: int) -> Image.Image | None:
    r = wt.RECT()
    u.GetWindowRect(h, ctypes.byref(r))
    w, hh = r.right - r.left, r.bottom - r.top
    wdc = u.GetWindowDC(h)
    mdc = g.CreateCompatibleDC(wdc)
    bmp = g.CreateCompatibleBitmap(wdc, w, hh)
    old = g.SelectObject(mdc, bmp)
    ok = u.PrintWindow(h, mdc, 2)  # PW_RENDERFULLCONTENT
    bi = BMI(ctypes.sizeof(BMI), w, -hh, 1, 32, 0, 0, 0, 0, 0, 0)
    buf = ctypes.create_string_buffer(w * hh * 4)
    g.GetDIBits(mdc, bmp, 0, hh, buf, ctypes.byref(bi), 0)
    g.SelectObject(mdc, old)
    g.DeleteObject(bmp)
    g.DeleteDC(mdc)
    u.ReleaseDC(h, wdc)
    return Image.frombuffer("RGBA", (w, hh), buf, "raw", "BGRA", 0, 1).convert("RGB") if ok else None


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--lang", default="uk", choices=["uk", "en"])
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "examples" / "show.exe")
    p.add_argument("--pages", default=",".join(README_PAGES), help="comma-separated states to save, or 'all'")
    a = p.parse_args()
    wanted = None if a.pages == "all" else set(a.pages.split(","))
    out = a.out / a.lang
    out.mkdir(parents=True, exist_ok=True)
    tmp = Path(tempfile.mkdtemp(prefix="movo-shots-"))
    suffix = "-en" if a.lang == "en" else ""
    cmd = [str(a.exe), "--check", str(tmp)] + (["--lang", "en"] if a.lang == "en" else [])
    proc = subprocess.Popen(cmd, env={**os.environ, "MOVO_QUIET_WINDOWS": "1"}, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    done: set[str] = set()
    try:
        end = time.monotonic() + 40
        while proc.poll() is None and time.monotonic() < end:
            for f in tmp.glob("*.rgba"):
                name = f.stem[: -len(suffix)] if suffix and f.stem.endswith(suffix) else f.stem
                if name in done or wanted is not None and name not in wanted:
                    continue
                time.sleep(0.05)
                page = content_of(f)
                # the settings window and «Що нового» may both be open: the one whose client area is the page's size
                hs = windows_of(proc.pid)
                hs.sort(key=lambda h: client_box(h)[2:] != page.size)
                for h in hs:
                    im = grab(h)
                    if im is not None:
                        x, y, cw, ch = client_box(h)
                        if page.size != (cw, ch):
                            page = page.resize((cw, ch), Image.LANCZOS)
                        im.paste(page, (x, y))
                        im.save(out / f"{name}.png")
                        done.add(name)
                        print(out / f"{name}.png", im.size)
                        break
            time.sleep(0.05)
    finally:
        if proc.poll() is None:
            proc.kill()
        for f in tmp.glob("*"):
            f.unlink()
        tmp.rmdir()
    if not done:
        raise SystemExit("no page grabbed")


if __name__ == "__main__":
    main()
