"""Converts the pill probe's snapshots (<name>.rgba: width, height as u32 LE, then RGBA rows) to PNG next to them.
Standard library only.

python tools/rgba_to_png.py <folder> [--crop x,y,w,h] [--zoom N]
  --crop / --zoom: also writes <name>-zoom.png, that part of the picture enlarged N times (nearest pixel), for
  looking at small details such as the button icons.
"""
import struct
import sys
import zlib
from pathlib import Path


def png(w: int, h: int, rgba: bytes) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\x00" + rgba[y * w * 4:(y + 1) * w * 4] for y in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b""))


def zoomed(w: int, rgba: bytes, crop: tuple, n: int) -> tuple[int, int, bytes]:
    x0, y0, cw, ch = crop
    out = bytearray()
    for y in range(ch * n):
        for x in range(cw * n):
            i = ((y0 + y // n) * w + x0 + x // n) * 4
            out += rgba[i:i + 4]
    return cw * n, ch * n, bytes(out)


if __name__ == "__main__":
    args = sys.argv[1:]
    crop = tuple(int(v) for v in args[args.index("--crop") + 1].split(",")) if "--crop" in args else None
    zoom = int(args[args.index("--zoom") + 1]) if "--zoom" in args else 8
    for f in sorted(Path(args[0]).glob("*.rgba")):
        data = f.read_bytes()
        w, h = struct.unpack("<II", data[:8])
        f.with_suffix(".png").write_bytes(png(w, h, data[8:]))
        if crop:
            zw, zh, z = zoomed(w, data[8:], crop, zoom)
            f.with_name(f.stem + "-zoom.png").write_bytes(png(zw, zh, z))
        f.unlink()
        print(f.with_suffix(".png"))
