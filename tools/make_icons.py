"""Draws the tray icons (a capsule like the pill: a white dot and four sound waves; blue idle, red recording) into
crates/app/icons/*.ico (built into the exe; rebuild after a change). Each size is drawn on its own at 16x
supersampling, so the small ones stay sharp.

.venv/Scripts/python.exe tools/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "crates" / "app" / "icons"
ICONS = {"idle": "#2b8cf0", "recording": "#e5484d"}
SIZES = [16, 20, 24, 32, 48, 64, 256]
SS = 16
HEIGHT, DOT, DOT_GAP, BAR, BAR_GAP = 74, 28, 8, 9, 5  # in 1/100 of the icon
WAVES = [0.30, 0.56, 0.72, 0.44]  # bar heights, share of the capsule height


def draw(color: str, size: int) -> Image.Image:
    s = size * SS
    u = s / 100
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, (50 - HEIGHT / 2) * u, 100 * u, (50 + HEIGHT / 2) * u), radius=HEIGHT / 2 * u, fill=color)
    n = len(WAVES)
    x = (100 - (DOT + DOT_GAP + n * BAR + (n - 1) * BAR_GAP)) / 2
    d.ellipse((x * u, (50 - DOT / 2) * u, (x + DOT) * u, (50 + DOT / 2) * u), fill="white")
    x += DOT + DOT_GAP
    for f in WAVES:
        h = HEIGHT * f
        d.rounded_rectangle((x * u, (50 - h / 2) * u, (x + BAR) * u, (50 + h / 2) * u), radius=BAR / 2 * u, fill="white")
        x += BAR + BAR_GAP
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
