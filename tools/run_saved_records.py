"""Runs the clean pass (`movo --record`) on copies of saved real records and prints each text beside the earlier ones.

python tools/run_saved_records.py [--root samples/records] [--out <folder>] [-- <extra movo --record options>]

Each subfolder of --root holds a record as the app keeps it with «Зберігати аудіо» on (me.wav, them.wav, meta.json)
plus, when copied from the app, draft-app.md (the live draft then) and record-before.md (the pass's text then).
The pass runs on a copy in --out (default: a temporary folder, deleted at the end), so the saved audio is never
changed. `samples/` is git-ignored: these are private recordings and stay out of the repository.
"""
import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def body(p: Path) -> str:
    if not p.exists():
        return "(none)"
    lines = p.read_text(encoding="utf-8").splitlines()
    return "\n".join(l for l in lines[1:] if l.strip()) or "(empty)"


def main() -> int:
    a = argparse.ArgumentParser()
    a.add_argument("--root", type=Path, default=ROOT / "samples" / "records")
    a.add_argument("--out", type=Path)
    a.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "movo.exe")
    a.add_argument("extra", nargs="*")
    o = a.parse_args()
    out = o.out or Path(tempfile.mkdtemp(prefix="movo-saved-records-"))
    failed = 0
    try:
        for src in sorted(d for d in o.root.iterdir() if (d / "me.wav").exists()):
            d = out / src.name
            shutil.rmtree(d, ignore_errors=True)
            d.mkdir(parents=True)
            for f in ("me.wav", "them.wav", "meta.json"):
                if (src / f).exists():
                    shutil.copy(src / f, d / f)
            r = subprocess.run([str(o.exe), "--record", str(d), "--keep-audio", *o.extra],
                               capture_output=True, text=True, encoding="utf-8", timeout=900)
            failed += r.returncode != 0
            print(f"=== {src.name}: exit {r.returncode} {r.stderr.strip()[-300:]}")
            print("--- draft then:\n" + body(src / "draft-app.md"))
            print("--- pass then:\n" + body(src / "record-before.md"))
            print("--- pass now:\n" + body(d / "record.md") + "\n")
    finally:
        if not o.out:
            shutil.rmtree(out, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
