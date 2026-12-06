"""Draws the tray icons and the app icon (built into the exe as its resource, see crates/app/build.rs) into crates/app/icons/*.ico, the settings window's own icon crates/settings-window/ui/icon.png (built into the exe; rebuild after a change) and the README's logo docs/logo.png: a
microphone with lines of text of different lengths on both sides, each ending just short of the mic's outline (voice
becomes text), no background; pale pink when idle, bright magenta while recording. Each size is drawn on its own at 16x supersampling, so the small ones stay sharp.

.venv/Scripts/python.exe tools/make_icons.py
"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "app" / "icons"
WINDOW_ICON = ROOT / "crates" / "settings-window" / "ui" / "icon.png"
LOGO = ROOT / "docs" / "logo.png"  # the README's header
ICONS = {"idle": "#ffb0d0", "recording": "#e6139b", "app": "#bd0078"}  # the brand: pale pink idle, bright magenta recording; app = the exe's and the windows' own icon in the deep brand purple (readable on a light taskbar)
SIZES = [16, 20, 24, 32, 48, 64, 256]
SS = 16
# in 1/100 of the icon
MIC_X = 50  # the mic's middle
STROKE = 8  # the holder, stem and base
LINE_H = 8  # thickness of a text line
GAP = 7  # between the mic's outline and a line
LINES = [(12, 10, 94), (32, 2, 98), (54, 4, 96), (76, 6, 88)]  # (middle height, left end, right end), like ragged text


def outline(y: float) -> float:
    """Half the mic's width at height y: capsule, holder, stem, base."""
    return 10 if y <= 40 else 21 if y <= 68 else STROKE / 2 if y <= 84 else 14


def draw(color: str, size: int) -> Image.Image:
    s = size * SS
    u = s / 100
    im = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    x = MIC_X
    d.rounded_rectangle(((x - 10) * u, 6 * u, (x + 10) * u, 54 * u), radius=10 * u, fill=color)  # capsule
    d.arc(((x - 21) * u, 18 * u, (x + 21) * u, 68 * u), 0, 180, fill=color, width=round(STROKE * u))  # holder
    d.rounded_rectangle(((x - STROKE / 2) * u, 64 * u, (x + STROKE / 2) * u, 88 * u), radius=1 * u, fill=color)  # stem
    d.rounded_rectangle(((x - 14) * u, 86 * u, (x + 14) * u, 94 * u), radius=4 * u, fill=color)  # base
    r = LINE_H / 2 * u
    for y, left, right in LINES:
        half = outline(y) + GAP
        for a, b in ((left, x - half), (x + half, right)):
            d.rounded_rectangle((a * u, (y - LINE_H / 2) * u, b * u, (y + LINE_H / 2) * u), radius=r, fill=color)
    return im.resize((size, size), Image.LANCZOS)


def bmp_entry(im: Image.Image) -> bytes:
    """One icon image as Windows' shell reads every size: a 32-bit DIB (BGRA rows bottom-up, height doubled for the
    AND mask, which stays empty as the alpha carries the shape)."""
    w, h = im.size
    header = struct.pack("<IiiHHIIiiII", 40, w, h * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    px = im.convert("RGBA").tobytes("raw", "BGRA")
    rows = b"".join(px[y * w * 4:(y + 1) * w * 4] for y in reversed(range(h)))
    mask = b"\0" * (((w + 31) // 32) * 4 * h)
    return header + rows + mask


def save_ico(path: Path, imgs: list[Image.Image]):
    """Sizes below 256 as DIBs, 256 as PNG (Pillow writes PNG for all, which the taskbar, search and notifications
    show as a blank icon)."""
    parts = []
    for im in imgs:
        if im.width >= 256:
            buf = io.BytesIO()
            im.save(buf, "PNG")
            parts.append(buf.getvalue())
        else:
            parts.append(bmp_entry(im))
    out = struct.pack("<HHH", 0, 1, len(imgs))
    offset = 6 + 16 * len(imgs)
    for im, data in zip(imgs, parts):
        out += struct.pack("<BBBBHHII", im.width % 256, im.height % 256, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    path.write_bytes(out + b"".join(parts))


def main():
    OUT.mkdir(exist_ok=True)
    for name, color in ICONS.items():
        p = OUT / f"{name}.ico"
        save_ico(p, [draw(color, n) for n in SIZES])
        print(p)
    draw(ICONS["app"], 128).save(WINDOW_ICON)
    print(WINDOW_ICON)
    draw(ICONS["app"], 256).save(LOGO, optimize=True)
    print(LOGO)


if __name__ == "__main__":
    main()
