"""The recording pill: a glass window at the screen edge (what is under it, lightly blurred and tinted; rounded
corners and a thin border from Windows) that follows the Windows light / dark setting and accent colour. A pulsing dot with rings, a timer, a level wave and the text
heard so far (three lines; new words fade in, the newest words the recognizer is least sure of are grey); a sheen runs
over it while the last words are recognized. Always on top, click-through, never takes focus. Slides in and out.

The glass: the pill is left out of screen capture (so screenshots and screen sharing do not show it either), grabs the
screen under itself GLASS_FPS times a second, blurs and tints it, and draws that as its background. With Windows
transparency effects off it is a solid colour.

Pill(level_provider, position, theme="auto").start(), then from any thread: show_recording(), set_text(sure, draft),
show_processing(), flash_success(), flash_failure(message), hide(). All Tk work runs on the pill's own thread.
"""
import ctypes
import ctypes.wintypes
import math
import threading
import time
from typing import Callable

import screengrab
import theme as wintheme

WIDTH = 480
PAD = 16
HEADER = 30
LINES = 3
FONT = ("Segoe UI", 12)
STATE_FONT = ("Segoe UI", 10)
BOTTOM_OFFSET = 90  # px from the screen's bottom edge to the pill's bottom
TOP_OFFSET = 60

# Glass per Windows mode. bg: the colour without glass and the one new words fade in from; tint: colour laid over
# the blurred screen and its share (0..1, lower = clearer glass).
PALETTES = {
    "dark": {"bg": "#2a2a2f", "tint": "#1e1e22", "tint_share": 0.42, "text": "#f4f4f6", "draft": "#a4a4ac",
             "state": "#d4d4da", "muted": "#a8a8b0", "border": "#5a5a62", "sheen": "#ffffff"},
    "light": {"bg": "#ececef", "tint": "#f4f4f6", "tint_share": 0.55, "text": "#17171b", "draft": "#62626a",
              "state": "#2e2e35", "muted": "#55555d", "border": "#ffffff", "sheen": None},  # None: the accent
}
GLASS_BLUR = 8  # px radius of the blur
GLASS_FPS = 8  # how often the glass looks at the screen under it again
RED = "#e24b4a"
STOP = 24  # px, the stop button (a circle right of the level wave)
STOP_HOVER = "#f0605f"
STOP_KEY = "#010203"  # the stop button window's see-through colour (outside the circle)
AMBER = "#ef9f27"
GREEN = "#3fb950"

ALPHA = 1.0  # window opacity once in place (the glass look comes from the background picture)
FPS = 40
WORD_FADE_S = 0.35  # a new word goes from invisible to full colour in this time
WORD_RISE_PX = 5  # and rises this far
SLIDE_S = 0.22
SUCCESS_HOLD_S = 0.4  # "Done" stays this long before the pill slides away
FAILURE_HOLD_S = 0.8  # a failure message (e.g. nothing heard) stays this long
SLIDE_PX = 36
SCROLL_EASE = 0.25  # share of the remaining distance the text scrolls per frame
RING_S = 1.4  # one ring from the dot outwards
RING_R = 13  # px the ring grows to
SHEEN_S = 1.3  # one pass of the sheen over the pill
SHEEN_W = 70  # px half-width of the sheen
MARK_S = 0.2  # the tick / cross is drawn in this time
SPIN_S = 0.9  # one turn of the spinner shown in the stop button's place while recognizing
BARS = 16
LEVEL_DB = (-58.0, -18.0)  # mic level (dBFS of a chunk) shown as an empty / full bar

LISTENING = "Слухаю…"
PROCESSING = "Розпізнаю…"
DONE = "Готово"


def _mix(a: str, b: str, t: float) -> str:
    t = max(0.0, min(1.0, t))
    x = [int(a[i:i + 2], 16) for i in (1, 3, 5)]
    y = [int(b[i:i + 2], 16) for i in (1, 3, 5)]
    return "#" + "".join(f"{round(p + (q - p) * t):02x}" for p, q in zip(x, y))


def _ease_out(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return 1 - (1 - t) ** 3


def _colorref(rgb: str) -> int:
    return int(rgb[5:7], 16) << 16 | int(rgb[3:5], 16) << 8 | int(rgb[1:3], 16)


class Pill:
    def __init__(self, level_provider: Callable[[], float], position: str = "bottom-center", theme: str = "auto",
                 on_stop: Callable[[], None] | None = None):
        self.level_provider = level_provider
        self.on_stop = on_stop  # the stop button was clicked (called on the pill's thread); None: no button
        self.position = position
        self.theme_mode = theme  # "auto" follows Windows; "light" / "dark" fixed
        self.root = None
        self._ready = threading.Event()
        self._mode = "hidden"  # hidden | recording | processing | flash
        self._words: list[dict] = []  # {"text", "final", "born", "turned"}
        self._scroll = 0.0
        self._levels = [0.0] * BARS
        self._smoothed = 0.0
        self._state_text = LISTENING
        self._dot = RED
        self._slide = None  # (start time, appearing, callback when done)
        self._x = self._y = 0
        self._hide_after = None
        self._started = 0.0  # when the recording began (timer)
        self._mode_since = 0.0
        self._theme = None
        self.p = PALETTES["dark"]
        self.accent = "#0078d4"
        self._glass = None  # PhotoImage of the blurred screen under the pill
        self._glass_src = None  # newest blurred picture from the glass thread (PIL image)
        self._glass_shown = None
        self._solid = False
        self.glass_hold = False  # True: keep the current glass picture (a check photographing the pill sets it)
        self._dy = 0  # how far the window is off its place while sliding
        self._widths: dict[str, int] = {}  # word -> px
        self.frame_ms: list[float] = []  # time each recent frame took to draw (checks read it)

    # --- public, any thread ---

    def start(self):
        threading.Thread(target=self._run, daemon=True, name="pill").start()
        self._ready.wait(timeout=3.0)

    def show_recording(self):
        look = self._look()
        self._call(lambda: self._enter("recording", LISTENING, RED, look))

    def show_processing(self):
        look = self._look()
        self._call(lambda: self._enter("processing", PROCESSING, AMBER, look))

    def set_text(self, sure: str, draft: str):
        self._call(lambda: self._set_words(sure, draft))

    def _look(self):
        """(Windows theme, glass picture) for the pill appearing now; made on the caller's thread, so the drawing
        thread does not stall on the screen grab and blur. No picture if the pill is already up."""
        th = wintheme.read(self.theme_mode)
        if self._mode != "hidden" and not (self._slide and not self._slide[1]):
            return th, None
        pal = PALETTES["light" if th.light else "dark"]
        return th, (None if not th.transparency else self._glass_picture(*self._home_xy, pal))

    def flash_success(self):
        self._call(lambda: self._flash(DONE, GREEN, SUCCESS_HOLD_S))

    def flash_failure(self, message: str):
        self._call(lambda: self._flash(message, RED, FAILURE_HOLD_S))

    def hide(self):
        self._call(self._leave)

    def shutdown(self):
        self._call(lambda: self.root.destroy())

    # --- Tk thread ---

    def _call(self, fn):
        if self.root:
            self.root.after(0, fn)

    def _run(self):
        import tkinter as tk
        import tkinter.font as tkfont

        self.root = root = tk.Tk()
        root.withdraw()
        root.overrideredirect(True)
        root.attributes("-topmost", True)
        root.attributes("-alpha", 0.0)
        self._font = tkfont.Font(root=root, family=FONT[0], size=FONT[1])
        self._state_font = tkfont.Font(root=root, family=STATE_FONT[0], size=STATE_FONT[1])
        self._line_h = self._font.metrics("linespace") + 2
        self._space = self._font.measure(" ")
        self._text_h = self._line_h * LINES
        self._h = PAD + HEADER + 6 + self._text_h + PAD
        self.c = tk.Canvas(root, width=WIDTH, height=self._h, highlightthickness=0, bd=0)
        self.c.pack()
        # the text gets its own canvas so lines scrolled out of view are cut off at its edges
        self.t = tk.Canvas(root, width=WIDTH - 2 * PAD, height=self._text_h, highlightthickness=0, bd=0)
        self.t.place(x=PAD, y=PAD + HEADER + 6)
        root.geometry(f"{WIDTH}x{self._h}+0+0")
        root.update_idletasks()
        self.hwnd = int(root.wm_frame(), 16)
        sw, sh = root.winfo_screenwidth(), root.winfo_screenheight()
        x = {"left": 30, "right": sw - WIDTH - 30}.get(self.position.split("-")[-1], (sw - WIDTH) // 2)
        self._home_xy = (x, TOP_OFFSET if self.position.startswith("top") else sh - BOTTOM_OFFSET - self._h)
        self._window_styles()
        self._make_stop()
        self._apply_theme(wintheme.read(self.theme_mode))
        from PIL import Image, ImageTk
        ImageTk.PhotoImage(Image.new("RGB", (WIDTH, self._h)), master=root)  # the first one is slow: not at the first show
        threading.Thread(target=self._glass_loop, daemon=True, name="pill-glass").start()
        self._ready.set()
        self._frame()
        root.mainloop()

    def _make_stop(self):
        """The stop button: its own small window over the pill (the pill itself lets clicks through), never
        activated by a click, so the focus stays in the window the text goes to."""
        import tkinter as tk

        self.stop = None
        if not self.on_stop:
            return
        self.stop = b = tk.Toplevel(self.root)
        b.withdraw()
        b.overrideredirect(True)
        b.attributes("-topmost", True)
        b.configure(bg=STOP_KEY)
        b.attributes("-transparentcolor", STOP_KEY)
        b.geometry(f"{STOP}x{STOP}+0+0")
        c = tk.Canvas(b, width=STOP, height=STOP, bg=STOP_KEY, highlightthickness=0, bd=0, cursor="hand2")
        c.pack()
        disc = c.create_oval(0, 0, STOP - 1, STOP - 1, fill=RED, outline="")
        q = STOP * 0.32
        c.create_rectangle(q, q, STOP - q, STOP - q, fill="#ffffff", outline="")
        c.bind("<Enter>", lambda _e: c.itemconfigure(disc, fill=STOP_HOVER))
        c.bind("<Leave>", lambda _e: c.itemconfigure(disc, fill=RED))
        c.bind("<ButtonRelease-1>", lambda _e: self.on_stop())
        b.update_idletasks()
        self.stop_hwnd = h = int(b.wm_frame(), 16)
        GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW = -20, 0x8000000, 0x80
        u = ctypes.windll.user32
        u.SetWindowLongW(h, GWL_EXSTYLE, u.GetWindowLongW(h, GWL_EXSTYLE) | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
        u.SetWindowDisplayAffinity(h, 0x11)  # not in the pill's glass picture either

    def _stop_xy(self) -> tuple[int, int]:
        return WIDTH - PAD - STOP, round(PAD + HEADER / 2 - STOP / 2)

    def _window_styles(self):
        GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW = -20, 0x80000, 0x20, 0x8000000, 0x80
        u = ctypes.windll.user32
        u.SetWindowLongW(self.hwnd, GWL_EXSTYLE, u.GetWindowLongW(self.hwnd, GWL_EXSTYLE) | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW)
        u.SetWindowDisplayAffinity(self.hwnd, 0x11)  # WDA_EXCLUDEFROMCAPTURE: the glass grabs what is under it
        round_ = ctypes.c_int(2)  # DWMWCP_ROUND
        ctypes.windll.dwmapi.DwmSetWindowAttribute(self.hwnd, 33, ctypes.byref(round_), 4)

    def _apply_theme(self, th: wintheme.Theme):
        if th == self._theme:
            return
        self._theme = th
        self.p = p = PALETTES["light" if th.light else "dark"]
        self.accent = th.accent
        for w in (self.root, self.c, self.t):
            w.configure(bg=p["bg"])
        self._solid = not th.transparency
        self._glass = self._glass_src = None
        border = ctypes.c_uint(_colorref(p["border"]))
        ctypes.windll.dwmapi.DwmSetWindowAttribute(self.hwnd, 34, ctypes.byref(border), 4)  # DWMWA_BORDER_COLOR

    def _enter(self, mode: str, state: str, dot: str, look=None):
        if self._hide_after:
            self.root.after_cancel(self._hide_after)
            self._hide_after = None
        was_hidden = self._mode == "hidden" or (self._slide and not self._slide[1])
        now = time.perf_counter()
        self._mode, self._mode_since = mode, now
        if self.stop:
            if mode == "recording":
                self.stop.deiconify()
            else:
                self.stop.withdraw()
        self._state_text, self._dot = state, dot
        if mode == "recording":
            self._words, self._scroll, self._levels = [], 0.0, [0.0] * BARS
            self._started = now
        if was_hidden:
            th, picture = look if look else (wintheme.read(self.theme_mode), None)
            self._apply_theme(th)
            self._x, self._y = self._home_xy
            self._glass_src = picture  # taken while the pill was hidden, so it needs no capture exclusion
            self._slide = (now, True, None)
            self._place(0.0)
            self.root.deiconify()
        if self.stop and mode == "recording":
            self.stop.lift()  # above the pill

    def _flash(self, text: str, color: str, hold: float):
        if self._mode == "hidden":
            self._enter("flash", text, color)
        self._mode, self._mode_since = "flash", time.perf_counter()
        if self.stop:
            self.stop.withdraw()
        self._state_text, self._dot = text, color
        now = time.perf_counter()
        for w in self._words:
            if not w["final"]:
                w["final"], w["turned"] = True, now
        self._hide_after = self.root.after(int(hold * 1000), self._leave)

    def _leave(self):
        self._hide_after = None
        if self._mode == "hidden":
            return

        def gone():
            self._mode = "hidden"
            self.root.withdraw()
            if self.stop:
                self.stop.withdraw()

        self._slide = (time.perf_counter(), False, gone)

    def _place(self, t: float):
        # t: 0 = off (below, transparent), 1 = in place
        e = _ease_out(t)
        dy = round(SLIDE_PX * (1 - e)) * (-1 if self.position.startswith("top") else 1)
        self._dy = dy
        self.root.geometry(f"+{self._x}+{self._y + dy}")
        self.root.attributes("-alpha", ALPHA * e)
        if self.stop:
            bx, by = self._stop_xy()
            self.stop.geometry(f"+{self._x + bx}+{self._y + dy + by}")
            self.stop.attributes("-alpha", e)

    def _set_words(self, sure: str, draft: str):
        now = time.perf_counter()
        new = [(w, True) for w in sure.split()] + [(w, False) for w in draft.split()]
        old = self._words
        words = []
        for i, (text, fin) in enumerate(new):
            same = i < len(old) and old[i]["text"] == text
            born = old[i]["born"] if same else now
            # a grey word that became sure turns to the text colour gradually instead of jumping
            turned = now if same and fin and not old[i]["final"] else (old[i]["turned"] if same else 0.0)
            words.append({"text": text, "final": fin, "born": born, "turned": turned})
        self._words = words

    def _frame(self):
        self.root.after(1000 // FPS, self._frame)
        if self._mode != "hidden":
            t0 = time.perf_counter()
            self._draw()
            self.frame_ms.append((time.perf_counter() - t0) * 1000)
            del self.frame_ms[:-400]

    def _glass_loop(self):
        """Own thread: picture of the screen under the pill, blurred and tinted, GLASS_FPS times a second while shown."""
        while True:
            if self._mode == "hidden" or self._solid or self.glass_hold or self._slide:
                time.sleep(0.05)
                continue
            t0 = time.perf_counter()
            self._glass_src = self._glass_picture(self._x, self._y, self.p)
            time.sleep(max(0.0, 1 / GLASS_FPS - (time.perf_counter() - t0)))

    def _glass_picture(self, x: int, y: int, p: dict):
        """The screen under the pill's place (x, y), blurred and tinted with palette p."""
        from PIL import Image, ImageFilter

        im = screengrab.grab(x, y, x + WIDTH, y + self._h)
        # blur and tint at a quarter of the size: the same soft look for a sixteenth of the work
        small = im.reduce(4).filter(ImageFilter.GaussianBlur(GLASS_BLUR / 4))
        tint = tuple(int(p["tint"][i:i + 2], 16) for i in (1, 3, 5))
        small = Image.blend(small, Image.new("RGB", small.size, tint), p["tint_share"])
        return small.resize(im.size, Image.BILINEAR)

    def _sheen_at(self, x: float, now: float) -> float:
        """0..1: how much of the sheen falls on canvas x (0 when not recognizing)."""
        if self._mode != "processing":
            return 0.0
        k = ((now - self._mode_since) % SHEEN_S) / SHEEN_S
        centre = -SHEEN_W + k * (WIDTH + 2 * SHEEN_W)
        return 0.55 * math.exp(-((x - centre) / SHEEN_W) ** 2)

    def _draw(self):
        now = time.perf_counter()
        if self._slide:
            start, appearing, done = self._slide
            k = (now - start) / SLIDE_S
            self._place(k if appearing else 1 - k)
            if k >= 1:
                self._slide = None
                if done:
                    done()
                    return
        p, c = self.p, self.c
        sheen = p["sheen"] or self.accent
        src = self._glass_src
        if src is not None and src is not self._glass_shown:
            from PIL import ImageTk
            self._glass, self._glass_shown = ImageTk.PhotoImage(src, master=self.root), src
        elif src is None:
            self._glass = None
        c.delete("all")
        if self._glass:
            c.create_image(0, -self._dy, image=self._glass, anchor="nw")
        cy = PAD + HEADER / 2
        dx = PAD + 6
        live = self._mode in ("recording", "processing")
        # rings from the dot while listening
        if self._mode == "recording":
            for off in (0.0, 0.5):
                k = ((now - self._started) / RING_S + off) % 1.0
                r = 5 + (RING_R - 5) * _ease_out(k)
                c.create_oval(dx - r, cy - r, dx + r, cy + r, outline=_mix(self._dot, p["bg"], k), width=1.5)
        pulse = 0.5 + 0.5 * math.sin(now * 2 * math.pi / 1.2)
        r = 4 + 1.5 * pulse if live else 5
        col = _mix(p["bg"], self._dot, 0.5 + 0.5 * pulse) if live else self._dot
        c.create_oval(dx - r, cy - r, dx + r, cy + r, fill=col, outline="")
        sx = PAD + 22
        c.create_text(sx, cy, text=self._state_text, anchor="w", font=self._state_font,
                      fill=_mix(p["state"], sheen, self._sheen_at(sx + 30, now)))
        if self._mode in ("recording", "processing"):
            s = int(now - self._started)
            tx = sx + self._state_font.measure(self._state_text) + 10
            c.create_text(tx, cy, text=f"{s // 60}:{s % 60:02d}", anchor="w", font=self._state_font, fill=p["muted"])
        # level wave in the Windows accent colour: newest bar on the right
        if self._mode == "recording":
            db = 20 * math.log10(max(1e-6, float(self.level_provider())))
            lv = min(1.0, max(0.0, (db - LEVEL_DB[0]) / (LEVEL_DB[1] - LEVEL_DB[0])))
            self._smoothed = self._smoothed * 0.5 + lv * 0.5
            self._levels = self._levels[1:] + [self._smoothed]
        elif self._mode == "processing":
            self._levels = [0.25 + 0.2 * math.sin(now * 6 - i * 0.5) for i in range(BARS)]
        else:
            self._levels = [v * 0.8 for v in self._levels]
        x = WIDTH - PAD - BARS * 6 - (STOP + 10 if self.stop else 0)
        bar = self._dot if self._mode == "flash" else self.accent
        for i, v in enumerate(self._levels):
            h = 3 + v * (HEADER - 8)
            c.create_rectangle(x + i * 6, cy - h / 2, x + i * 6 + 3, cy + h / 2, fill=bar, outline="")
        if self.stop and self._mode == "processing":
            # spinner in the stop button's place: an arc that turns and breathes
            bx, by = self._stop_xy()
            k = (now - self._mode_since) / SPIN_S
            ext = 200 + 70 * math.sin(k * math.pi)
            m = 3
            c.create_oval(bx + m, by + m, bx + STOP - m, by + STOP - m, outline=_mix(p["bg"], self.accent, 0.3), width=2.5)
            c.create_arc(bx + m, by + m, bx + STOP - m, by + STOP - m, start=-k * 360 % 360, extent=ext,
                         style="arc", outline=self.accent, width=2.5)
        if self.stop and self._mode == "flash":
            # the result in the same place: a green tick (text pasted) or a red cross (nothing heard), drawn in
            bx, by = self._stop_xy()
            k = _ease_out((now - self._mode_since) / MARK_S)
            r = STOP / 2 * (0.6 + 0.4 * k)
            cx, cy2 = bx + STOP / 2, by + STOP / 2
            c.create_oval(cx - r, cy2 - r, cx + r, cy2 + r, fill=self._dot, outline="")
            u = STOP / 24  # the marks are laid out on a 24 px button
            if self._dot == GREEN:
                pts = [(cx - 5 * u, cy2 + 0.5 * u), (cx - 1.5 * u, cy2 + 4 * u), (cx + 5.5 * u, cy2 - 4 * u)]
                l1 = math.dist(pts[0], pts[1])
                d = k * (l1 + math.dist(pts[1], pts[2]))
                if d <= l1:
                    f = d / l1
                    line = [pts[0], (pts[0][0] + (pts[1][0] - pts[0][0]) * f, pts[0][1] + (pts[1][1] - pts[0][1]) * f)]
                else:
                    f = (d - l1) / math.dist(pts[1], pts[2])
                    line = pts[:2] + [(pts[1][0] + (pts[2][0] - pts[1][0]) * f, pts[1][1] + (pts[2][1] - pts[1][1]) * f)]
                if k > 0.05:
                    c.create_line(*[v for pt in line for v in pt], fill="#ffffff", width=2.5, capstyle="round", joinstyle="round")
            else:
                e = 4.5 * u * k
                c.create_line(cx - e, cy2 - e, cx + e, cy2 + e, fill="#ffffff", width=2.5, capstyle="round")
                c.create_line(cx - e, cy2 + e, cx + e, cy2 - e, fill="#ffffff", width=2.5, capstyle="round")
        self._draw_text(now, sheen)

    def _draw_text(self, now: float, sheen: str):
        p, t = self.p, self.t
        t.delete("all")
        if self._glass:
            t.create_image(-PAD, -(PAD + HEADER + 6) - self._dy, image=self._glass, anchor="nw")
        width = WIDTH - 2 * PAD
        space = self._space
        x, line = 0, 0
        laid = []
        for w in self._words:
            wd = self._widths.get(w["text"])
            if wd is None:
                wd = self._widths[w["text"]] = self._font.measure(w["text"])
            if x and x + wd > width:
                x, line = 0, line + 1
            laid.append((w, x, wd, line))
            x += wd + space
        lines = line + 1 if laid else 0
        target = max(0, lines - LINES) * self._line_h
        self._scroll += (target - self._scroll) * SCROLL_EASE
        if abs(target - self._scroll) < 0.5:
            self._scroll = target
        for w, x, wd, line in laid:
            y = line * self._line_h - self._scroll
            if y + self._line_h < 0:
                continue
            k = _ease_out((now - w["born"]) / WORD_FADE_S)
            base = p["text"] if w["final"] else p["draft"]
            if w["final"] and w["turned"]:
                base = _mix(p["draft"], p["text"], _ease_out((now - w["turned"]) / WORD_FADE_S))
            base = _mix(base, sheen, self._sheen_at(PAD + x + wd / 2, now))
            t.create_text(x, y + WORD_RISE_PX * (1 - k), text=w["text"], anchor="nw", fill=_mix(p["bg"], base, k), font=self._font)
