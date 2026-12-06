"""Checks that the pill's button icons stay centred in their circles at the scales the pill is drawn at (the screen's
scale times the pill's size, 70-160 %, so also uneven ones): runs the pill probe with --snapshots --size <factor>,
converts the recording snapshot to PNG, measures it with icon_centres.py, and checks the circles really have that
scale (24 px times the factor), so a factor that does not reach the pill fails instead of checking 100 % again.

python -X utf8 tools/check_icons.py [--probe target/release/examples/probe.exe]

The probe shows the pill for ~7 s per scale (no input or focus); its own checks are not judged here (they compare with
the screen's real scale). Snapshots go to a temporary folder, removed after.
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCALES = ["0.7", "0.85", "1", "1.15", "1.25", "1.3", "1.5", "1.6", "1.75", "2", "2.4"]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--probe", type=Path, default=ROOT / "target" / "release" / "examples" / "probe.exe")
    a = p.parse_args()
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-icons-"))
    fails = []
    try:
        for sc in SCALES:
            d = tmp / sc
            d.mkdir()
            subprocess.run([str(a.probe), "--size", sc, "--snapshots", str(d)],
                           env={**os.environ, "TINYASR_PTT_QUIET_WINDOWS": "1"}, capture_output=True, timeout=60)
            if not (d / "recording.rgba").exists():
                print(f"FAIL {sc}: no snapshot from the probe")
                fails.append(sc)
                continue
            subprocess.run([sys.executable, str(ROOT / "tools" / "rgba_to_png.py"), str(d)], check=True,
                           capture_output=True)
            r = subprocess.run([sys.executable, str(ROOT / "tools" / "icon_centres.py"), str(d / "recording.png")],
                               capture_output=True, text=True)
            lines = r.stdout.strip().splitlines()
            sizes = [int(m.group(2)) - int(m.group(1)) + 1 for m in re.finditer(r"circle x (\d+)\.\.(\d+)", r.stdout)]
            scaled = all(abs(w - 24 * float(sc)) <= 1.5 for w in sizes)
            ok = r.returncode == 0 and len(lines) == 2 and scaled  # stop and cancel, at this scale
            print(f"{'PASS' if ok else 'FAIL'} {float(sc):.0%}: " + "; ".join(lines))
            if not ok:
                fails.append(sc)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print("all passed" if not fails else f"FAILED at scales {fails}")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
