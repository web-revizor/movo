"""Measures how far each button icon sits from its circle's centre in a pill snapshot PNG (written by rgba_to_png.py,
filter-0 rows): for every circle (coloured, opaque pixels in the header right of x0) the centre of its white icon
pixels (weighted by whiteness) against the circle's own centre. Offsets in pixels; |offset| <= 0.25 counts as centred.
Any screen scale: the snapshot's width against the pill's 480 logical pixels gives it (probe snapshots made with
SLINT_SCALE_FACTOR=1.5).

python tools/icon_centres.py <snapshot.png> [x0]
"""
import struct
import sys
import zlib
from pathlib import Path


def read_png(path: Path) -> tuple[int, int, bytes]:
    data = path.read_bytes()
    pos, w, h, idat = 8, 0, 0, b""
    while pos < len(data):
        n = struct.unpack(">I", data[pos:pos + 4])[0]
        kind, body = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + n]
        if kind == b"IHDR":
            w, h = struct.unpack(">II", body[:8])
        elif kind == b"IDAT":
            idat += body
        pos += 12 + n
    raw = zlib.decompress(idat)
    rows = [raw[y * (w * 4 + 1) + 1:(y + 1) * (w * 4 + 1)] for y in range(h)]
    return w, h, b"".join(rows)


def main():
    path = Path(sys.argv[1])
    w, h, px = read_png(path)
    scale = w / 480
    x0 = int(sys.argv[2]) if len(sys.argv) > 2 else int(400 * scale)
    top, bottom = int(15 * scale), int(47 * scale) + 1  # the header's rows
    bg = px[(5 * w + x0) * 4:(5 * w + x0) * 4 + 3]
    def at(x, y):
        i = (y * w + x) * 4
        return px[i], px[i + 1], px[i + 2]
    def differs(c):
        return sum(abs(a - b) for a, b in zip(c, bg)) > 40
    # columns of the header (logical y 15..47) that hold anything but the background, grouped into circles
    cols = [x for x in range(x0, w) if any(differs(at(x, y)) for y in range(top, bottom))]
    groups, cur = [], []
    for x in cols:
        if cur and x != cur[-1] + 1:
            groups.append(cur)
            cur = []
        cur.append(x)
    if cur:
        groups.append(cur)
    bad = 0
    for g in groups:
        ys = [y for y in range(top, bottom) if any(differs(at(x, y)) for x in g)]
        cx, cy = (g[0] + g[-1] + 1) / 2, (ys[0] + ys[-1] + 1) / 2
        sw = sx = sy = 0.0
        for y in ys:
            for x in g:
                r, gg, b = at(x, y)
                white = max(0, min(r, gg, b) - 150) / 105  # icon pixels are white, the discs are not
                sw += white
                sx += white * (x + 0.5)
                sy += white * (y + 0.5)
        if sw == 0:
            continue
        dx, dy = sx / sw - cx, sy / sw - cy
        ok = abs(dx) <= 0.25 and abs(dy) <= 0.25
        bad += not ok
        print(f"{'OK ' if ok else 'OFF'} circle x {g[0]}..{g[-1]} y {ys[0]}..{ys[-1]}: icon offset dx {dx:+.2f} dy {dy:+.2f}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
