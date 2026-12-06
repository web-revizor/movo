"""Draws the tray icons and the app icon (built into the exe as its resource, see crates/app/build.rs) into crates/app/icons/*.ico and the settings window's own icon crates/settings-window/ui/icon.png (built into the exe; rebuild after a change): sound waves that end
in a text caret, no background (voice becomes text); pale pink when idle, bright magenta while recording. Each size is drawn on its
own at 16x supersampling, so the small ones stay sharp.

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
BAR_X, BAR_H, BAR_W = [4, 20, 36, 52], [26, 52, 76, 46], 11  # in 1/100 of the icon


def draw(color: str, size: int) -> Image.Image:
    s = size * SS
    u = s / 100
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    for x, h in zip(BAR_X, BAR_H):
        d.rounded_rectangle((x * u, (50 - h / 2) * u, (x + BAR_W) * u, (50 + h / 2) * u), radius=BAR_W / 2 * u, fill=color)
    d.rounded_rectangle((74 * u, 12 * u, 86 * u, 88 * u), radius=5 * u, fill=color)  # caret stem
    d.rounded_rectangle((64 * u, 12 * u, 96 * u, 21 * u), radius=4 * u, fill=color)  # top serif
    d.rounded_rectangle((64 * u, 79 * u, 96 * u, 88 * u), radius=4 * u, fill=color)  # bottom serif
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
