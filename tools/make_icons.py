"""Draws the tray icons (a white microphone on a coloured disc) into crates/app/icons/*.ico (built into the exe; rebuild after a change).

.venv/Scripts/python.exe tools/make_icons.py
"""
from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "crates" / "app" / "icons"
ICONS = {"idle": "#0078d4", "recording": "#e5484d"}
S = 256


def draw(color: str) -> Image.Image:
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.ellipse((4, 4, S - 4, S - 4), fill=color)
    w = 18
    d.rounded_rectangle((98, 44, 158, 150), radius=30, fill="white")  # capsule
    d.arc((70, 80, 186, 180), start=0, end=180, fill="white", width=w)  # holder
    d.line((128, 180, 128, 212), fill="white", width=w)  # stand
    d.line((96, 212, 160, 212), fill="white", width=w)  # base
    return im


def main():
    OUT.mkdir(exist_ok=True)
    for name, color in ICONS.items():
        p = OUT / f"{name}.ico"
        draw(color).save(p, sizes=[(16, 16), (20, 20), (24, 24), (32, 32), (48, 48), (64, 64)])
        print(p)


if __name__ == "__main__":
    main()
