"""What a change of the look moved: the settings window's pictures (`show --check` writes <state>.rgba) against those before it.

uv run --with numpy --with pillow python -X utf8 tools/look_diff.py <variant> <folder of show --check> --base
  before the change: keeps the pictures as the base of the variant (uk-dark, en-brand, any name); a base is never replaced
... tools/look_diff.py <variant> [<folder of show --check>] [--sheet] [--only <part of a name>]
  keeps them as the last round in place of the one before (no folder: the last round again) and prints for every state
  the share of points that differ clearly and the box they lie in, the largest first
  --sheet: for every state that differs, before | after | the differing points in red, as sheet/<variant>/<state>.png
  --far N: how far apart two points must be in one channel to count (default 24; 1 finds every shade)
  --out <folder>: where all of it lies; by itself `look-diff` beside the build cache `target` leads to

The pictures are packed into PNG without loss. The raw ones take some 10 MB each: they are deleted from the given folder,
each after its packed copy has been read back the same.
"""
import argparse
import shutil
import struct
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent.parent


def raw(f: Path) -> Image.Image:
    data = f.read_bytes()
    return Image.frombytes("RGBA", struct.unpack("<II", data[:8]), data[8:])


def pack(f: Path, to: Path) -> None:
    picture, packed = raw(f), to / f"{f.stem}.png"
    picture.save(packed)
    with Image.open(packed) as back:
        if back.mode != "RGBA" or back.size != picture.size or back.tobytes() != picture.tobytes():
            sys.exit(f"{packed} differs from {f}: nothing more is deleted")
    f.unlink()


def keep(folder: Path, to: Path) -> None:
    pictures = sorted(folder.glob("*.rgba"))
    if not pictures:
        sys.exit(f"no .rgba pictures in {folder}")
    if to.exists():
        shutil.rmtree(to)
    to.mkdir(parents=True)
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda f: pack(f, to), pictures))
    print(f"{len(pictures)} pictures kept in {to}")


def read(f: Path) -> np.ndarray:
    with Image.open(f) as picture:
        return np.asarray(picture.convert("RGB")).astype(np.int16)


p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
p.add_argument("variant")
p.add_argument("folder", type=Path, nargs="?")
p.add_argument("--base", action="store_true")
p.add_argument("--out", type=Path, default=(ROOT / "target").resolve().parent / "look-diff")
p.add_argument("--sheet", action="store_true")
p.add_argument("--only", default="")
p.add_argument("--far", type=int, default=24)
a = p.parse_args()
if Path(a.variant).name != a.variant or a.variant in ("", ".", ".."):
    p.error("the variant is a plain name")
if a.out == ROOT / "look-diff":
    p.error("`target` leads to no build cache: say --out")
before, after, sheet = (a.out / part / a.variant for part in ("base", "last", "sheet"))
if a.base:
    if a.folder is None:
        p.error("--base needs the folder of pictures")
    if before.exists():
        sys.exit(f"{before} is there already: a base is made once; move it away by hand for a new one")
    keep(a.folder, before)
    sys.exit()
if not before.exists():
    sys.exit(f"no base of {a.variant} in {a.out}")
if a.folder:
    keep(a.folder, after)
if a.sheet and sheet.exists():
    shutil.rmtree(sheet)

names = [{f.stem for f in d.glob("*.png") if a.only in f.stem} for d in (before, after)]
for one, other, d in (names[0], names[1], before), (names[1], names[0], after):
    for n in sorted(one - other):
        print(f"only in {d}: {n}")
rows, same = [], 0
for n in sorted(names[0] & names[1]):
    b, c = read(before / f"{n}.png"), read(after / f"{n}.png")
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
        sheet.mkdir(parents=True, exist_ok=True)
        mark = (c // 3 + 120).astype(np.uint8)
        mark[off] = (220, 30, 30)
        Image.fromarray(np.hstack([b.astype(np.uint8), c.astype(np.uint8), mark])).save(sheet / f"{n}.png")
for share, n, box in sorted(rows, reverse=True):
    print(f"{share:6.2f} %  {n}  {box}")
print(f"{same} the same, {len(rows)} differ")
