"""Draws the tray icons into crates/app/icons/*.ico (built into the exe; rebuild after a change): sound waves that end
in a text caret, no background (voice becomes text); blue when idle, red while recording. Each size is drawn on its
own at 16x supersampling, so the small ones stay sharp.

.venv/Scripts/python.exe tools/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "crates" / "app" / "icons"
ICONS = {"idle": "#3b9bff", "recording": "#ff5a5f"}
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


if __name__ == "__main__":
    main()
