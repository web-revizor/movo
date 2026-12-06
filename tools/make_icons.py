"""Draws the tray icons and the app icon (built into the exe as its resource, see crates/app/build.rs) into crates/app/icons/*.ico and the settings window's own icon crates/settings-window/ui/icon.png (built into the exe; rebuild after a change): two
upright voice bars, then three lines of text (voice becomes text), no background; pale pink when idle, bright magenta while
recording. Each size is drawn on its own at 16x supersampling, so the small ones stay sharp.

.venv/Scripts/python.exe tools/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "app" / "icons"
WINDOW_ICON = ROOT / "crates" / "settings-window" / "ui" / "icon.png"
ICONS = {"idle": "#ffb0d0", "recording": "#e6139b", "app": "#bd0078"}  # the brand: pale pink idle, bright magenta recording; app = the exe's and the windows' own icon in the deep brand purple (readable on a light taskbar)
SIZES = [16, 20, 24, 32, 48, 64, 256]
SS = 16
# in 1/100 of the icon: voice bars (left, top, bottom), text lines (left, right, middle); one thickness for all
VOICE = [(4, 30, 70), (18, 14, 86)]
LINES = [(34, 96, 26), (34, 96, 50), (34, 74, 74)]
STROKE = 10


def draw(color: str, size: int) -> Image.Image:
    s = size * SS
    u = s / 100
    r = STROKE / 2 * u
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    for x, top, bottom in VOICE:
        d.rounded_rectangle((x * u, top * u, (x + STROKE) * u, bottom * u), radius=r, fill=color)
    for left, right, y in LINES:
        d.rounded_rectangle((left * u, (y - STROKE / 2) * u, right * u, (y + STROKE / 2) * u), radius=r, fill=color)
    return im.resize((size, size), Image.LANCZOS)


def main():
    OUT.mkdir(exist_ok=True)
    for name, color in ICONS.items():
        p = OUT / f"{name}.ico"
        imgs = [draw(color, n) for n in SIZES]
        imgs[-1].save(p, sizes=[(n, n) for n in SIZES], append_images=imgs[:-1])
        print(p)
    draw(ICONS["app"], 128).save(WINDOW_ICON)
    print(WINDOW_ICON)


if __name__ == "__main__":
    main()
