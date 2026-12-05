"""Checks that the pill's button icons stay centred in their circles at common screen scales: runs the pill probe with
--snapshots under SLINT_SCALE_FACTOR (100, 125, 150, 175, 200 %), converts the recording snapshot to PNG and measures
it with icon_centres.py.

python -X utf8 tools/check_icons.py [--probe target/release/examples/probe.exe]

The probe shows the pill for ~7 s per scale (no input or focus); its own checks are not judged here (they compare with
the screen's real scale). Snapshots go to a temporary folder, removed after.
"""
import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCALES = ["1", "1.25", "1.5", "1.75", "2"]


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
            subprocess.run([str(a.probe), "--snapshots", str(d)], env={**os.environ, "SLINT_SCALE_FACTOR": sc},
                           capture_output=True, timeout=60)
            if not (d / "recording.rgba").exists():
                print(f"FAIL {sc}: no snapshot from the probe")
                fails.append(sc)
                continue
            subprocess.run([sys.executable, str(ROOT / "tools" / "rgba_to_png.py"), str(d)], check=True,
                           capture_output=True)
            r = subprocess.run([sys.executable, str(ROOT / "tools" / "icon_centres.py"), str(d / "recording.png")],
                               capture_output=True, text=True)
            lines = r.stdout.strip().splitlines()
            ok = r.returncode == 0 and len(lines) == 2  # stop and cancel
            print(f"{'PASS' if ok else 'FAIL'} {float(sc):.0%}: " + "; ".join(lines))
            if not ok:
                fails.append(sc)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print("all passed" if not fails else f"FAILED at scales {fails}")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
