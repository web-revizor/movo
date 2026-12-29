"""Screenshots for the READMEs taken from the screen, as Windows draws the windows: rounded corners, frame, shadow
and the pill's glass, all the same on every picture.

python -X utf8 tools/screen_shots.py [--lang uk|en|both] [--pages all] [--only settings|pill]
  [--look brand|windows] [--out docs/screenshots]

--look: the settings window as new users meet it (brand, the default) or as Windows.

Takes the screen for about a minute: covers every monitor with a plain backdrop window, then shows the settings window
on screen (show.exe --screen, active, at 200,150; the pages that lay out side by side in a wide window, and the open
conversation of "records" and "summary", in a wide one: the sizes are in show.rs screen_states) state by state and the pill (probe.exe --screen, let into screen
capture) at recording, processing, success, failure, the call prompt (offer) and a conversation being recorded. Each
state is cut from the screen with a margin around the window, its corners rounded, and saved as <out>/<lang>/<page>.png
and <out>/pill/<lang>/<state>.png (the pill's texts are in that language too). Before each picture the backdrop goes right under the window, and the picture is refused
(nothing written, exit 1) when another program's window is between them or the margin is not the backdrop: no foreign
screen content gets into a picture. Run it when nobody is
working at the PC: the backdrop and the windows take the focus. Sample values only, no real data. By default only the
settings pages the READMEs show are saved (README_PAGES); --pages all saves every state; --only takes just the settings
window or just the pill. Needs Pillow and the built
examples (cargo build --release -p pill -p settings-window --examples). Everything it starts is closed at the end, also
on failure.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import shutil
import subprocess
import tempfile
import time
import tkinter as tk
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ROOT / "target" / "release" / "examples"
README_PAGES = ("records", "summary", "button", "text", "pill")
# in the order probe.rs --screen shows them; the call prompt is a window of its own
PILL_STATES = ("recording", "processing", "success", "failure", "offer", "conversation")
BACKDROP = "#c9ced6"  # plain light grey: the dark windows and their shadow stand out on it
MARGIN = 40  # around the window, at 100 % screen scale: room for the shadow
RADIUS = 14  # of the picture's own corners, at 100 %

ctypes.windll.shcore.SetProcessDpiAwareness(2)
u, g, dwm = ctypes.windll.user32, ctypes.windll.gdi32, ctypes.windll.dwmapi
u.GetDC.restype = wt.HDC
u.FindWindowW.restype = wt.HWND
u.FindWindowW.argtypes = [wt.LPCWSTR, wt.LPCWSTR]
u.EnumWindows.argtypes = [ctypes.c_void_p, wt.LPARAM]
u.GetWindowThreadProcessId.argtypes = [wt.HWND, ctypes.POINTER(wt.DWORD)]
u.IsWindowVisible.argtypes = [wt.HWND]
u.GetDpiForWindow.argtypes = [wt.HWND]
g.CreateCompatibleDC.restype = wt.HDC
g.CreateCompatibleBitmap.restype = wt.HBITMAP
g.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
g.CreateCompatibleDC.argtypes = [wt.HDC]
g.SelectObject.argtypes = [wt.HDC, wt.HGDIOBJ]
g.SelectObject.restype = wt.HGDIOBJ
g.BitBlt.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.HDC, ctypes.c_int, ctypes.c_int, wt.DWORD]
g.GetDIBits.argtypes = [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
g.DeleteObject.argtypes = [wt.HGDIOBJ]
g.DeleteDC.argtypes = [wt.HDC]
u.ReleaseDC.argtypes = [wt.HWND, wt.HDC]
dwm.DwmGetWindowAttribute.argtypes = [wt.HWND, wt.DWORD, ctypes.c_void_p, wt.DWORD]
u.GetWindow.argtypes = [wt.HWND, wt.UINT]
u.GetWindow.restype = wt.HWND
u.GetAncestor.argtypes = [wt.HWND, wt.UINT]
u.GetAncestor.restype = wt.HWND
u.SetWindowPos.argtypes = [wt.HWND, wt.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, wt.UINT]
u.GetWindowTextW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
u.GetClassNameW.argtypes = [wt.HWND, wt.LPWSTR, ctypes.c_int]
u.GetWindowLongW.argtypes = [wt.HWND, ctypes.c_int]


class BMI(ctypes.Structure):
    _fields_ = [("size", wt.DWORD), ("w", wt.LONG), ("h", wt.LONG), ("planes", wt.WORD), ("bits", wt.WORD),
                ("comp", wt.DWORD), ("img", wt.DWORD), ("xp", wt.LONG), ("yp", wt.LONG), ("used", wt.DWORD), ("imp", wt.DWORD)]


def visible_rect(h) -> tuple[int, int, int, int]:
    """The window as seen: without the invisible resize border (DWMWA_EXTENDED_FRAME_BOUNDS)."""
    r = wt.RECT()
    dwm.DwmGetWindowAttribute(h, 9, ctypes.byref(r), ctypes.sizeof(r))
    return r.left, r.top, r.right, r.bottom


def screen(box: tuple[int, int, int, int]) -> Image.Image:
    x0, y0, x1, y1 = box
    w, hh = x1 - x0, y1 - y0
    src = u.GetDC(None)
    dc = g.CreateCompatibleDC(src)
    bm = g.CreateCompatibleBitmap(src, w, hh)
    old = g.SelectObject(dc, bm)
    g.BitBlt(dc, 0, 0, w, hh, src, x0, y0, 0x00CC0020 | 0x40000000)  # SRCCOPY | CAPTUREBLT: layered windows too
    buf = ctypes.create_string_buffer(w * hh * 4)
    bi = BMI(ctypes.sizeof(BMI), w, -hh, 1, 32, 0, 0, 0, 0, 0, 0)
    g.GetDIBits(dc, bm, 0, hh, buf, ctypes.byref(bi), 0)
    g.SelectObject(dc, old)
    g.DeleteObject(bm)
    g.DeleteDC(dc)
    u.ReleaseDC(None, src)
    return Image.frombuffer("RGBA", (w, hh), buf, "raw", "BGRA", 0, 1).convert("RGB")


def window_title(h) -> str:
    buf = ctypes.create_unicode_buffer(256)
    u.GetWindowTextW(h, buf, 256)
    return buf.value


def foreign_between(h, backdrop, box: tuple[int, int, int, int]) -> list[str]:
    """Visible windows of other processes stacked between `h` and the backdrop and reaching into `box`: they would
    show in the picture (through the pill's glass too). Empty when only the backdrop is behind."""
    mine = wt.DWORD()
    u.GetWindowThreadProcessId(h, ctypes.byref(mine))
    found, w = [], u.GetWindow(h, 2)  # GW_HWNDNEXT: the next window below
    while w and w != backdrop:
        p, cloaked = wt.DWORD(), wt.DWORD()
        u.GetWindowThreadProcessId(w, ctypes.byref(p))
        dwm.DwmGetWindowAttribute(w, 14, ctypes.byref(cloaked), ctypes.sizeof(cloaked))  # DWMWA_CLOAKED
        if p.value != mine.value and u.IsWindowVisible(w) and not cloaked.value:
            x0, y0, x1, y1 = visible_rect(w)
            if x1 > box[0] and x0 < box[2] and y1 > box[1] and y0 < box[3] and x1 > x0 and y1 > y0:
                cls = ctypes.create_unicode_buffer(256)
                u.GetClassNameW(w, cls, 256)
                top = " topmost" if u.GetWindowLongW(w, -20) & 0x8 else ""
                found.append(f"{window_title(w) or '(no title)'} [{cls.value}{top} {x0},{y0},{x1},{y1}] (process {p.value})")
        w = u.GetWindow(w, 2)
    return found


def edge_off_backdrop(im: Image.Image, corner: int, band: int) -> float:
    """The share of the picture's outer ring `band` pixels wide (corners left out) that is not the backdrop: its
    colour, or the same colour darkened at most by half (the window's shadow reaches the lower edge)."""
    want = tuple(int(BACKDROP[i:i + 2], 16) for i in (1, 3, 5))

    def foreign(c) -> bool:
        k = sum(c[:3]) / sum(want)
        return not 0.5 <= k <= 1.03 or max(abs(a - k * b) for a, b in zip(c[:3], want)) > 8

    px, w, hh = im.load(), im.width, im.height
    rows = [*range(band), *range(hh - band, hh)]
    cols = [*range(band), *range(w - band, w)]
    ring = [(x, y) for x in range(corner, w - corner) for y in rows]
    ring += [(x, y) for y in range(corner, hh - corner) for x in cols]
    off = sum(1 for p in ring if foreign(px[p]))
    return off / max(len(ring), 1)


def card(h, path: Path, backdrop):
    """The window with a margin of backdrop around it, the picture's corners rounded. Refuses (no file written) when
    anything but the backdrop would show around or through the window."""
    scale = u.GetDpiForWindow(h) / 96
    m = round(MARGIN * scale)
    x0, y0, x1, y1 = visible_rect(h)
    box = (x0 - m, y0 - m, x1 + m, y1 + m)
    if others := foreign_between(h, backdrop, box):
        raise SystemExit(f"{path.name}: other windows between it and the backdrop, not saved: {others}")
    im = screen(box).convert("RGBA")
    if (off := edge_off_backdrop(im, round(RADIUS * scale) + 2, round(10 * scale))) > 0.002:
        raise SystemExit(f"{path.name}: {off:.0%} of the margin is not the backdrop, not saved")
    mask = Image.new("L", im.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, im.width - 1, im.height - 1), radius=round(RADIUS * scale), fill=255)
    im.putalpha(mask)
    path.parent.mkdir(parents=True, exist_ok=True)
    im.save(path, optimize=True)
    print(path, im.size, flush=True)


def window_of(pid: int, min_width: int = 300):
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def cb(h, _):
        p = wt.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and u.IsWindowVisible(h):
            x0, _, x1, _ = visible_rect(h)
            if x1 - x0 >= min_width:
                found.append(h)
        return True

    u.EnumWindows(cb, 0)
    return found[0] if found else None


class Backdrop:
    """A plain window over every monitor, under the windows being taken."""

    def __init__(self):
        self.tk = tk.Tk()
        x, y = u.GetSystemMetrics(76), u.GetSystemMetrics(77)
        w, h = u.GetSystemMetrics(78), u.GetSystemMetrics(79)
        self.tk.overrideredirect(True)
        self.tk.configure(bg=BACKDROP)
        self.tk.geometry(f"{w}x{h}+{x}+{y}")
        self.pump(0.5)
        self.hwnd = u.GetAncestor(self.tk.winfo_id(), 2)  # GA_ROOT: the top-level window Windows stacks

    def lift(self):
        """Back above every ordinary window (one activated meanwhile would show around or through the next ones)."""
        u.SetWindowPos(self.hwnd, 0, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010)  # HWND_TOP; NOSIZE | NOMOVE | NOACTIVATE
        self.pump(0.2)

    def under(self, h):
        """Right under `h` again: a window activated since the last picture, or always on top, is covered."""
        flags = 0x0001 | 0x0002 | 0x0010  # NOSIZE | NOMOVE | NOACTIVATE
        u.SetWindowPos(h, -1, 0, 0, 0, 0, flags)  # HWND_TOPMOST: over other programs' always-on-top windows too
        u.SetWindowPos(self.hwnd, h, 0, 0, 0, 0, flags)
        self.pump(0.3)

    def pump(self, seconds: float):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.tk.update()
            time.sleep(0.01)

    def close(self):
        self.tk.destroy()


def drive(bd: Backdrop, cmd: list, tmp: Path, states: list[str], take, timeout: float = 60):
    """Runs an example in --screen mode and takes each state it reports ready."""
    bd.lift()
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        end = time.monotonic() + timeout
        for s in states:
            while not (tmp / f"{s}.ready").exists():
                if proc.poll() is not None or time.monotonic() > end:
                    raise SystemExit(f"{cmd[0]}: no {s} state (exit {proc.poll()})")
                bd.pump(0.02)
            take(proc.pid, s)
            (tmp / f"{s}.done").write_bytes(b"")
        while proc.poll() is None and time.monotonic() < end:
            bd.pump(0.05)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(5)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--lang", default="both", choices=["uk", "en", "both"])
    p.add_argument("--pages", default=",".join(README_PAGES), help="comma-separated settings states to save, or 'all'")
    p.add_argument("--only", choices=["settings", "pill"], help="take only the settings window or only the pill")
    p.add_argument("--look", default="brand", choices=["brand", "windows"], help="the look of the settings window")
    p.add_argument("--out", type=Path, default=ROOT / "docs" / "screenshots")
    a = p.parse_args()
    # in the order show.rs --screen goes through them (screen_states there)
    states = ["records", "button", "text", "microphone", "pill", "system", "button-learning", "summary"]
    wanted = set(states) if a.pages == "all" else set(a.pages.split(","))
    langs = ["uk", "en"] if a.lang == "both" else [a.lang]
    tmp = Path(tempfile.mkdtemp(prefix="movo-screen-shots-"))
    bd = Backdrop()
    try:
        for lang in langs if a.only != "pill" else []:
            d = tmp / lang
            d.mkdir()
            suffix = "-en" if lang == "en" else ""

            def take_page(pid, s, lang=lang):
                h = window_of(pid)
                if h and s.removesuffix("-en") in wanted:
                    bd.under(h)
                    card(h, a.out / lang / f"{s.removesuffix('-en')}.png", bd.hwnd)

            cmd = [str(EXAMPLES / "show.exe"), "--screen", str(d), "--look", a.look] + (["--lang", "en"] if lang == "en" else [])
            drive(bd, cmd, d, [s + suffix for s in states], take_page)
        for lang in langs if a.only != "settings" else []:
            d = tmp / f"pill-{lang}"
            d.mkdir()

            def take_pill(_pid, s, lang=lang):
                h = u.FindWindowW(None, "movo-offer" if s == "offer" else "tinyasr-pill")
                if h:
                    bd.under(h)
                    card(h, a.out / "pill" / lang / f"{s}.png", bd.hwnd)

            cmd = [str(EXAMPLES / "probe.exe"), "--screen", str(d)] + (["--lang", "en"] if lang == "en" else [])
            drive(bd, cmd, d, list(PILL_STATES), take_pill)
    finally:
        bd.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
