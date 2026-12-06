"""Runs the clean pass (`movo --record`) on test calls and scores each with check_record.

python -X utf8 tools/run_record.py [--names uk-mixed,uk-women,uk-mixed-echo]
    [--model F:/Models/stt/tinyasr/en-ru-uk.tzf] [--emb 3dspeaker-campp] [--threshold 0.6] [--threads 4]
    [--mem 3072] [--time 600] [--out results.md]

For each name, copies samples/dialog/<name>/me.wav and them.wav into a fresh record folder under a temporary
directory, runs target/release/movo.exe --record on it under guarded-run (memory and time limits, below-normal
priority, peak memory recorded), then tools/check_record.py (skipped for a call without truth.rttm, e.g. a load test). Prints a Markdown table (DER, speakers, WER of «Вони»,
echoes, pass time, audio length, peak MB); --out writes it too. The temporary folders are removed at the end.
The speech model defaults to MOVO_TEST_MODEL.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "movo.exe"
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
MODELS = ROOT / "models" / "diarize"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--names", default="uk-mixed,uk-women,uk-mixed-echo")
    ap.add_argument("--model", default=os.environ.get("MOVO_TEST_MODEL", ""))
    ap.add_argument("--emb", default="3dspeaker-campp")
    ap.add_argument("--threshold", default="0.6")
    ap.add_argument("--threads", default="4")
    ap.add_argument("--mem", default="3072")
    ap.add_argument("--time", default="600")
    ap.add_argument("--out")
    a = ap.parse_args()
    if not a.model:
        print("--model or MOVO_TEST_MODEL needed", file=sys.stderr)
        return 1
    rows = ["| call | DER | speakers | WER «Вони» | echoes | lines (Я) | pass s | audio s | peak MB |",
            "|---|---|---|---|---|---|---|---|---|"]
    failed = False
    with tempfile.TemporaryDirectory() as tmp:
        for name in [n for n in a.names.split(",") if n]:
            src = ROOT / "samples" / "dialog" / name
            rec = Path(tmp) / name / "2026-12-06_14-05-00"
            rec.mkdir(parents=True)
            for f in ["me.wav", "them.wav"]:
                shutil.copy(src / f, rec / f)
            cmd = ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", a.mem, "-TimeSec", a.time, "--",
                   str(EXE), "--record", str(rec), "--model", a.model, "--lang", "uk",
                   "--seg", str(MODELS / "segmentation.onnx"), "--emb", str(MODELS / f"{a.emb}.onnx"),
                   "--threshold", a.threshold, "--threads", a.threads]
            p = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace",
                               creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS)
            out = p.stdout + p.stderr
            if p.returncode != 0:
                print(f"{name}: exit {p.returncode}\n{out[-1500:]}", file=sys.stderr)
                failed = True
                continue
            m = re.search(r"pass: ([\d.]+) s for ([\d.]+) s audio", out)
            mem = re.search(r"mem_peak_mb=(\d+)", out)
            keep = ROOT / ".superpowers" / "record-runs" / f"{name}.md"
            keep.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(rec / "record.md", keep)
            if not (src / "truth.rttm").exists():
                rows.append(f"| {name} | - | - | - | - | - | {m.group(1) if m else '?'} | {m.group(2) if m else '?'} | "
                            f"{mem.group(1) if mem else '?'} |")
                print(rows[-1], flush=True)
                continue
            c = subprocess.run([sys.executable, "-X", "utf8", str(ROOT / "tools" / "check_record.py"), str(src),
                                str(rec), "--json"], capture_output=True, text=True, encoding="utf-8")
            r = json.loads(c.stdout)
            rows.append(f"| {name} | {r['der']:.3f} | {r['speakers_found']} / {r['speakers_true']} | "
                        f"{r['wer_them']:.3f} | {r['echoes']} | {r['lines']} ({r['me_lines']}) | "
                        f"{m.group(1) if m else '?'} | {m.group(2) if m else '?'} | {mem.group(1) if mem else '?'} |")
            print(rows[-1], flush=True)
    text = "\n".join(rows) + "\n"
    print(text)
    if a.out:
        Path(a.out).write_text(text, encoding="utf-8", newline="\n")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
