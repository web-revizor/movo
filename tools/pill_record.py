"""Records the call prompt and the conversation pill for the promo video as PNG sequences.

python -X utf8 tools/pill_record.py --out DIR [--lang uk|en] [--size 2] [--exe target/release/examples/probe.exe]

Build first: cargo build --release -p pill --example probe (tools/build-low.ps1 on a PC in use).
Runs the example's --record mode (dark look, solid background, --size times the usual size) and writes into DIR:
  offer/NNNN.png          the call prompt for Telegram, one per frame (30 fps), off every screen;
  conversation/NNNN.png   a conversation being recorded, its text growing; the pill shows at its usual place on the
                          screen for about 5 s, never active;
  meta.json               frames and image size of each.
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

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
PARTS = ("offer", "conversation")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--lang", default="uk", choices=["uk", "en"])
    p.add_argument("--size", default="2")
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "examples" / "probe.exe")
    a = p.parse_args()
    if not a.exe.exists():
        raise SystemExit(f"missing {a.exe}: cargo build --release -p pill --example probe")
    tmp = Path(tempfile.mkdtemp(prefix="movo-pill-"))
    try:
        cmd = [str(a.exe), "--record", str(tmp), "--size", a.size] + (["--lang", "en"] if a.lang == "en" else [])
        env = {**os.environ, "MOVO_QUIET_WINDOWS": "1"}
        r = subprocess.run(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
        if r.returncode != 0 or not (tmp / "done").exists():
            raise SystemExit(f"the recording stopped early (exit {r.returncode})")
        meta = {"fps": 30}
        for part in PARTS:
            out = a.out / part
            out.mkdir(parents=True, exist_ok=True)
            for f in out.glob("[0-9][0-9][0-9][0-9].png"):
                f.unlink()
            raws = sorted((tmp / part).glob("*.rgba"))
            if not raws:
                raise SystemExit(f"no {part} frames")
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
        (a.out / "meta.json").write_text(json.dumps(meta, indent=2))
        print(f"{meta['offer']['frames']} + {meta['conversation']['frames']} frames -> {a.out}")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
