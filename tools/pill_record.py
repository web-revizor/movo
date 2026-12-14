"""Records the call prompt and the conversation pill for the promo video as PNG sequences.

python -X utf8 tools/pill_record.py --out DIR [--lang uk|en] [--size 2] [--parts offer,conversation]
    [--exe target/release/examples/probe.exe]

Build first: cargo build --release -p pill --example probe (tools/build-low.ps1 on a PC in use).
Runs the example's --record mode (dark look, solid background, --size times the usual size) and writes into DIR:
  offer/NNNN.png          the call prompt for Telegram, one per frame (30 fps), off every screen;
  conversation/NNNN.png   a conversation being recorded, its text growing; the pill shows at its usual place on the
                          screen for about 5 s, never active;
  dictation/NNNN.png      a sentence dictated (recording, processing, success); word/: one word so;
  clipboard/NNNN.png      the text left on the clipboard (its notice until it slides away);
  compact/NNNN.png        a conversation without text: folds into a dot after 5 s, then unfolds as if the cursor were
                          on it; frames padded to the largest, kept to the top-right corner the pill folds toward;
  meta.json               frames and image size of each part recorded (earlier parts' entries are kept).
--parts picks the parts (default offer,conversation: the first promo's).
Earlier NNNN.png in DIR are deleted first. Raw frames go to a temporary folder. Needs Pillow.
"""
import argparse
import json
import os
import shutil
import struct
import subprocess
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
PARTS = ("offer", "conversation", "dictation", "word", "clipboard", "compact")
# parts whose window changes size on the way: padded to the largest, the anchor says where the picture stays
PADDED = {"compact": (1.0, 0.0), "dictation": (0.5, 0.5), "word": (0.5, 0.5), "clipboard": (0.5, 0.5)}
# parts whose window changes size get the rounded corners Windows gives it (picture pixels), as the video cannot
ROUNDED = {"compact": 16}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--lang", default="uk", choices=["uk", "en"])
    p.add_argument("--size", default="2")
    p.add_argument("--parts", default="offer,conversation")
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "examples" / "probe.exe")
    a = p.parse_args()
    parts = a.parts.split(",")
    for part in parts:
        if part not in PARTS:
            raise SystemExit(f"unknown part {part}: {', '.join(PARTS)}")
    if not a.exe.exists():
        raise SystemExit(f"missing {a.exe}: cargo build --release -p pill --example probe")
    tmp = Path(tempfile.mkdtemp(prefix="movo-pill-"))
    try:
        cmd = [str(a.exe), "--record", str(tmp), "--size", a.size, "--parts", a.parts] + (["--lang", "en"] if a.lang == "en" else [])
        env = {**os.environ, "MOVO_QUIET_WINDOWS": "1"}
        r = subprocess.run(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
        if r.returncode != 0 or not (tmp / "done").exists():
            raise SystemExit(f"the recording stopped early (exit {r.returncode})")
        meta_file = a.out / "meta.json"
        meta = json.loads(meta_file.read_text()) if meta_file.exists() else {}
        meta["fps"] = 30
        for part in parts:
            out = a.out / part
            out.mkdir(parents=True, exist_ok=True)
            for f in out.glob("[0-9][0-9][0-9][0-9].png"):
                f.unlink()
            raws = sorted((tmp / part).glob("*.rgba"))
            if not raws:
                raise SystemExit(f"no {part} frames")
            if part in PADDED:
                meta[part] = save_padded(raws, out, PADDED[part], ROUNDED.get(part, 0))
                continue
            # the window may still have its earlier size for the first frames: those are left out
            size = struct.unpack("<II", raws[-1].read_bytes()[:8])
            first = 0
            while struct.unpack("<II", raws[first].read_bytes()[:8]) != size:
                first += 1
            raws = raws[first:]
            for i, raw in enumerate(raws):
                data = raw.read_bytes()
                w, h = struct.unpack("<II", data[:8])
                if (w, h) != size:
                    raise SystemExit(f"{part} frame {first + i} is {w}x{h}, the last is {size[0]}x{size[1]}")
                Image.frombuffer("RGBA", (w, h), data[8:], "raw", "RGBA", 0, 1).save(out / f"{i:04d}.png", compress_level=1)
            if first:
                print(f"{part}: {first} first frames at another size left out")
            meta[part] = {"frames": len(raws), "width": size[0], "height": size[1]}
        meta_file.write_text(json.dumps(meta, indent=2))
        print(", ".join(f"{p} {meta[p]['frames']}" for p in parts) + f" frames -> {a.out}")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def save_padded(raws: list[Path], out: Path, anchor: tuple[float, float], radius: int) -> dict:
    """Frames of changing size, each set into the largest size at `anchor` (0..1 of the free room, x and y), with
    corners rounded by `radius` (0: none)."""
    sizes = [struct.unpack("<II", r.read_bytes()[:8]) for r in raws]
    # the first frames may still show the window at the previous part's size: those are left out
    settled = sizes[min(5, len(sizes) - 1)]
    first = 0
    while sizes[first] != settled:
        first += 1
    raws, sizes = raws[first:], sizes[first:]
    w, h = max(s[0] for s in sizes), max(s[1] for s in sizes)
    for i, raw in enumerate(raws):
        data = raw.read_bytes()
        fw, fh = sizes[i]
        pic = Image.frombuffer("RGBA", (fw, fh), data[8:], "raw", "RGBA", 0, 1).copy()
        if radius:
            mask = Image.new("L", (fw * 4, fh * 4), 0)
            r = min(radius, fw // 2, fh // 2) * 4
            ImageDraw.Draw(mask).rounded_rectangle((0, 0, fw * 4 - 1, fh * 4 - 1), r, fill=255)
            pic.putalpha(mask.resize((fw, fh), Image.LANCZOS))
        im = Image.new("RGBA", (w, h), (0, 0, 0, 0))
        im.paste(pic, (round((w - fw) * anchor[0]), round((h - fh) * anchor[1])))
        im.save(out / f"{i:04d}.png", compress_level=1)
    return {"frames": len(raws), "width": w, "height": h}


if __name__ == "__main__":
    main()
