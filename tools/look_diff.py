"""Compares two folders of the settings window's pictures (`show --check` writes <state>.rgba): what a change of the look moved.

uv run --with numpy --with pillow python -X utf8 tools/look_diff.py <before> <after> [--sheet <folder>] [--only <part of a name>]
  prints for every state the share of points that differ clearly and the box they lie in, the largest first
  --sheet: for every state that differs, before | after | the differing points in red, as <state>.png
  --far N: how far apart two points must be in one channel to count (default 24; 1 finds every shade)
"""
import argparse
import struct
from pathlib import Path

import numpy as np
from PIL import Image


def read(f: Path) -> np.ndarray:
    data = f.read_bytes()
    w, h = struct.unpack("<II", data[:8])
    return np.frombuffer(data, np.uint8, offset=8).reshape(h, w, 4)[..., :3].astype(np.int16)


p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("before", type=Path)
p.add_argument("after", type=Path)
p.add_argument("--sheet", type=Path)
p.add_argument("--only", default="")
p.add_argument("--far", type=int, default=24)
a = p.parse_args()

names = [{f.stem for f in d.glob("*.rgba") if a.only in f.stem} for d in (a.before, a.after)]
for one, other, d in (names[0], names[1], a.before), (names[1], names[0], a.after):
    for n in sorted(one - other):
        print(f"only in {d}: {n}")
rows, same = [], 0
for n in sorted(names[0] & names[1]):
    b, c = read(a.before / f"{n}.rgba"), read(a.after / f"{n}.rgba")
    if b.shape != c.shape:
        print(f"another size: {n} {b.shape[1]}x{b.shape[0]} -> {c.shape[1]}x{c.shape[0]}")
        continue
    off = np.abs(b - c).max(axis=2) >= a.far
    if not off.any():
        same += 1
        continue
    ys, xs = np.where(off)
    rows.append((off.mean() * 100, n, (int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1)))
    if a.sheet:
        a.sheet.mkdir(parents=True, exist_ok=True)
        mark = (c // 3 + 120).astype(np.uint8)
        mark[off] = (220, 30, 30)
        Image.fromarray(np.hstack([b.astype(np.uint8), c.astype(np.uint8), mark])).save(a.sheet / f"{n}.png")
for share, n, box in sorted(rows, reverse=True):
    print(f"{share:6.2f} %  {n}  {box}")
print(f"{same} the same, {len(rows)} differ")
