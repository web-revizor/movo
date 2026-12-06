"""Makes one zoomed picture of the pill's buttons and marks in every state at several pill sizes, to judge by eye
whether they are centred and sharp (a pixel metric misjudges shapes like a tick).

.venv\\Scripts\\python.exe tools/icon_sheet.py [--out dev-docs/screens/pill/icons.png] [--probe target/release/examples/probe.exe]

Runs the pill probe with --snapshots --size <factor> for 70, 100, 125 and 160 % (the pill shows off screen and
inactive for ~7 s each), crops the header's right end of each state (recording: stop and cancel; processing; done;
failed) and puts them in rows, one per size, enlarged to about the same height. Needs Pillow (requirements.txt).
Snapshots go to a temporary folder, removed after; writes only --out.
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
SIZES = ["0.7", "1", "1.25", "1.6"]
STATES = ["recording", "processing", "success", "failure"]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, default=ROOT / "dev-docs" / "screens" / "pill" / "icons.png")
    p.add_argument("--probe", type=Path, default=ROOT / "target" / "release" / "examples" / "probe.exe")
    a = p.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-icon-sheet-"))
    try:
        rows = []
        for sc in SIZES:
            d = tmp / sc
            d.mkdir()
            subprocess.run([str(a.probe), "--size", sc, "--snapshots", str(d)],
                           env={**os.environ, "TINYASR_PTT_QUIET_WINDOWS": "1"}, capture_output=True, timeout=60)
            subprocess.run([sys.executable, str(ROOT / "tools" / "rgba_to_png.py"), str(d)], check=True, capture_output=True)
            s, tiles = float(sc), []
            for st in STATES:
                im = Image.open(d / f"{st}.png").convert("RGB")
                x0, y0 = int(400 * s), int(12 * s)
                crop = im.crop((x0, y0, x0 + int(70 * s), y0 + int(38 * s)))
                z = max(1, round(8 / s))
                tiles.append(crop.resize((crop.width * z, crop.height * z), Image.NEAREST))
            row = Image.new("RGB", (sum(t.width + 10 for t in tiles), max(t.height for t in tiles)), (60, 60, 60))
            x = 0
            for t in tiles:
                row.paste(t, (x, 0))
                x += t.width + 10
            rows.append(row)
        out = Image.new("RGB", (max(r.width for r in rows), sum(r.height + 10 for r in rows)), (60, 60, 60))
        y = 0
        for r in rows:
            out.paste(r, (0, y))
            y += r.height + 10
        a.out.parent.mkdir(parents=True, exist_ok=True)
        out.save(a.out)
        print(a.out)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
