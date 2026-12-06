"""Draws the tray icons and the app icon (built into the exe as its resource, see crates/app/build.rs) into crates/app/icons/*.ico and the settings window's own icon crates/settings-window/ui/icon.png (built into the exe; rebuild after a change): the letter M
drawn as one wave stroke, then a plain text cursor, no background (voice becomes text); pale pink when idle, bright magenta while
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
# in 1/100 of the icon
M_WAVE, M_WIDTH = [(9, 80), (9, 26), (33, 60), (57, 26), (57, 80)], 13
CURSOR_X, CURSOR_W, CURSOR_TOP, CURSOR_BOTTOM = 80, 11, 8, 92


def draw(color: str, size: int) -> Image.Image:
    s = size * SS
    u = s / 100
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    pts = [(x * u, y * u) for x, y in M_WAVE]
    d.line(pts, fill=color, width=round(M_WIDTH * u), joint="curve")
    r = M_WIDTH / 2 * u
    for x, y in pts:  # round ends and joints
        d.ellipse((x - r, y - r, x + r, y + r), fill=color)
    d.rounded_rectangle((CURSOR_X * u, CURSOR_TOP * u, (CURSOR_X + CURSOR_W) * u, CURSOR_BOTTOM * u), radius=CURSOR_W / 2 * u, fill=color)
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
