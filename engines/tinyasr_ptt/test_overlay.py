"""Check of the recording pill with the real recognizer: a WAV is fed at speaking pace while the probe window has the focus.

.venv/Scripts/python.exe -X utf8 engines/tinyasr_ptt/test_overlay.py [audio.wav] [--seconds 12] [--shot out.png]

Checks: the focus stays where it was (the probe window, if Windows lets it take the focus); the pill is click-through, no-activate, on screen at its place and opaque after the
slide-in; the text arrives split into sure and draft words; the pill hides after the success flash.
--shot saves a picture of the pill mid-recording. Starts and closes its own probe window.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import subprocess
import threading
import sys
import time
import wave
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import asr  # noqa: E402
from dictate import Dictation, load_config, place  # noqa: E402
from overlay import ALPHA, Pill  # noqa: E402

u = ctypes.windll.user32
# a window in another process that holds the focus during the check; striped with text, under the pill's place,
# so the glass has something to blur in the pictures
PROBE = """
import tkinter as t
r = t.Tk(); r.title('focus probe')
sw, sh = r.winfo_screenwidth(), r.winfo_screenheight()
r.geometry(f'600x300+{(sw - 600) // 2}+{sh - 360}')
c = t.Canvas(r, width=600, height=300, highlightthickness=0); c.pack()
for i in range(0, 600, 30):
    c.create_rectangle(i, 0, i + 30, 300, fill=['#e24b4a', '#ef9f27', '#3fb950', '#378add', '#7f77dd', '#ffffff'][i // 30 % 6], outline='')
for y in range(10, 300, 22):
    c.create_text(8, y, text='ТЕКСТ ЗА ВІКНОМ ' * 6, anchor='w', font=('Segoe UI', 11, 'bold'))
r.after(200, r.focus_force); r.mainloop()
"""
# --backdrop live: a small focus holder in a corner, so the pill sits over whatever is on the screen
PROBE_SMALL = "import tkinter as t; r = t.Tk(); r.title('focus probe'); r.geometry('220x60+40+40'); r.after(200, r.focus_force); r.mainloop()"
fails = []
skipped = []


def check(ok: bool, what: str):
    print(("PASS " if ok else "FAIL ") + what)
    if not ok:
        fails.append(what)


def alpha(h: int) -> float:
    a = ctypes.c_ubyte()
    flags = wt.DWORD()
    if not u.GetLayeredWindowAttributes(h, None, ctypes.byref(a), ctypes.byref(flags)):
        return -1.0
    return a.value / 255 if flags.value & 2 else 1.0


def title_of(h: int) -> str:
    b = ctypes.create_unicode_buffer(64)
    u.GetWindowTextW(h, b, 64)
    return b.value


def rect(h: int):
    r = wt.RECT()
    u.GetWindowRect(h, ctypes.byref(r))
    return r.left, r.top, r.right, r.bottom


def picture(pill: Pill, h: int, path: str, margin: int = 0):
    """The pill is left out of screen capture (its glass needs that): let it in for this one picture; margin: px of
    the screen around it."""
    from PIL import ImageGrab
    pill.glass_hold = True
    for w in (h, pill.stop_hwnd):
        u.SetWindowDisplayAffinity(w, 0)
    time.sleep(0.15)
    l, t, r, b = rect(h)
    sw, sh = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
    ImageGrab.grab(bbox=(max(0, l - margin), max(0, t - margin), min(sw, r + margin), min(sh, b + margin))).save(path)
    for w in (h, pill.stop_hwnd):
        u.SetWindowDisplayAffinity(w, 0x11)
    pill.glass_hold = False


def skip(what: str):
    print("SKIP " + what)
    skipped.append(what)


def tk_click(pill: Pill):
    """The stop button's release event generated inside Tk: the real mouse stays untouched (Tk reads the real cursor
    position, so posted window messages can't stand in for a click). Where the button sits is checked separately."""
    c = pill.stop.winfo_children()[0]
    pill.root.after(0, lambda: c.event_generate("<ButtonRelease-1>"))
    time.sleep(0.15)


def click(x: int, y: int):
    """A real left click at (x, y); the cursor goes back where it was."""
    old = wt.POINT()
    u.GetCursorPos(ctypes.byref(old))
    u.SetCursorPos(x, y)
    time.sleep(0.05)
    u.mouse_event(0x2, 0, 0, 0, 0)  # left down
    time.sleep(0.03)
    u.mouse_event(0x4, 0, 0, 0, 0)  # left up
    time.sleep(0.15)
    u.SetCursorPos(old.x, old.y)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("wav", nargs="?", default=str(HERE.parent.parent / "samples" / "tg-crop-12-32.wav"))
    p.add_argument("--seconds", type=float, default=12.0)
    p.add_argument("--shot", help="picture of the pill mid-recording; <name>-processing.png while recognizing, <name>-done.png at the tick")
    p.add_argument("--theme", choices=["auto", "light", "dark"], default="auto")
    p.add_argument("--backdrop", choices=["stripes", "live"], default="stripes",
                   help="stripes: a striped window under the pill; live: whatever is on the screen")
    p.add_argument("--quiet", action="store_true",
                   help="for use while someone works on the PC: no focus window, the stop button is clicked with a Tk event "
                        "messages instead of the mouse, focus checks are skipped")
    p.add_argument("--margin", type=int, default=0, help="px of the screen around the pill in the pictures")
    p.add_argument("--processing-seconds", type=float, default=0.0,
                   help="stay in the recognizing state this long before finishing (to see the spinner)")
    a = p.parse_args()

    with wave.open(a.wav, "rb") as w:
        rate = w.getframerate()
        x = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
        x = x.reshape(-1, w.getnchannels()).mean(axis=1)[: int(a.seconds * rate)]

    cfg = load_config()
    models = asr.Models(place(cfg["dll"]), place(cfg["model"]), int(cfg["threads"]))
    level = {"v": 0.0}
    seen = {"calls": 0, "draft": 0, "sure": 0}
    stops = []
    pill = Pill(level_provider=lambda: level["v"], position=cfg["overlay_position"], theme=a.theme,
                on_stop=lambda: stops.append(time.perf_counter()))
    pill.start()

    def on_text(sure, draft):
        seen["calls"] += 1
        seen["draft"] += bool(draft)
        seen["sure"] += bool(sure)
        pill.set_text(sure, draft)

    note = None if a.quiet else subprocess.Popen([sys.executable, "-c", PROBE if a.backdrop == "stripes" else PROBE_SMALL])

    def focus_check(what: str):
        if a.quiet:
            skip(f"{what} (--quiet)")
        else:
            check(u.GetForegroundWindow() == fg, f"{what} (now {title_of(u.GetForegroundWindow())!r})")

    try:
        fg = 0
        for _ in range(0 if a.quiet else 30):  # Windows may refuse to hand the focus over; then the check runs on whatever has it
            time.sleep(0.1)
            fg = u.GetForegroundWindow()
            u.GetWindowTextW(fg, title := ctypes.create_unicode_buffer(64), 64)
            if title.value == "focus probe":
                break
        if not a.quiet:
            print(f"focus holder: {title.value!r}")
        d = Dictation(models, cfg, on_text=on_text)
        d.start(rate, [])
        pill.show_recording()
        step = rate // 50
        t0 = time.perf_counter()
        h = 0
        shot_done = False
        clicked = False
        for i in range(0, len(x), step):
            c = x[i:i + step]
            d.feed(c)
            level["v"] = float(np.sqrt(np.mean(c * c)))
            el = time.perf_counter() - t0
            if not h and el > 0.6:
                h = pill.hwnd
                check(h != 0, "pill window exists")
                ex = u.GetWindowLongW(h, -20)
                check(bool(ex & 0x20) and bool(ex & 0x8000000), "click-through and no-activate styles")
                aff = wt.DWORD()
                u.GetWindowDisplayAffinity(h, ctypes.byref(aff))
                check(aff.value == 0x11, f"left out of screen capture (affinity {aff.value:#x})")
                check(abs(alpha(h) - ALPHA) < 0.02, f"full opacity after slide-in (alpha {alpha(h):.2f})")
                l, t, r, b = rect(h)
                sw, sh = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
                check(0 <= l and r <= sw and 0 <= t and b <= sh, f"on screen at {l},{t}-{r},{b} of {sw}x{sh}")
            if h and not clicked and el > a.seconds * 0.5:
                clicked = True
                l, t, r, b = rect(h)
                bx, by = r - 16 - 12, t + 16 + 15  # the stop button's centre (PAD + STOP / 2 from the right, header middle)
                bh = u.GetAncestor(u.WindowFromPoint(wt.POINT(bx, by)), 2)  # GA_ROOT: the top window, not the canvas in it
                check(bh == pill.stop_hwnd, "stop button is on top at its place")
                th = u.GetAncestor(u.WindowFromPoint(wt.POINT(l + 60, b - 30)), 2)
                check(th not in (h, pill.stop_hwnd), "the rest of the pill lets clicks through")
                n = len(stops)
                if a.quiet:
                    tk_click(pill)
                    check(len(stops) == n + 1, "the stop button's click handler reaches the app (Tk event)")
                    skip("a real mouse click on the stop button (--quiet)")
                else:
                    click(bx, by)
                    check(len(stops) == n + 1, "a click on the stop button reaches the app")
                time.sleep(0.3)  # the hover colour fades back before the picture
                focus_check("focus unchanged after the click")
            if a.shot and not shot_done and el > a.seconds * 0.8 and h:
                picture(pill, h, a.shot, a.margin)
                shot_done = True
            time.sleep(max(0.0, (i + step) / rate - (time.perf_counter() - t0)))
        ms = sorted(pill.frame_ms)
        p95, worst = ms[int(len(ms) * 0.95)], ms[-1]
        check(p95 < 12 and worst < 40, f"frames drawn fast (p95 {p95:.1f} ms, worst {worst:.1f} ms, {len(ms)} frames; budget {1000 // 40} ms)")
        focus_check("focus unchanged while recording")
        pill.show_processing()
        if a.shot:
            shot2 = str(Path(a.shot).with_name(Path(a.shot).stem + "-processing.png"))
            threading.Timer(0.05 + a.processing_seconds * 0.6, lambda: picture(pill, h, shot2, a.margin)).start()
        time.sleep(a.processing_seconds)
        text = d.stop()
        pill.flash_success()
        if a.shot:
            shot3 = str(Path(a.shot).with_name(Path(a.shot).stem + "-done.png"))
            threading.Timer(0.25, lambda: picture(pill, h, shot3, a.margin)).start()
        check(seen["calls"] > 3 and seen["draft"] > 0, f"live text with drafts ({seen['calls']} updates, {seen['draft']} with draft)")
        check(seen["sure"] > seen["calls"] // 2, f"sure (white) words in most updates ({seen['sure']} of {seen['calls']})")
        print(f"text: {text}")
        time.sleep(1.2)
        check(not u.IsWindowVisible(h), "hidden after the success flash")
        check(not u.IsWindowVisible(pill.stop_hwnd), "stop button hidden with it")
        focus_check("focus unchanged at the end")
    finally:
        if note:
            note.terminate()
        pill.shutdown()
    print()
    print(f"{'FAILED: ' + str(fails) if fails else 'all passed'}" + (f"; not verified: {skipped}" if skipped else ""))
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
