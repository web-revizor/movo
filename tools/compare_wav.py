"""Runs the dictation pipeline (dictate.py --wav) on WAV files with switches on / off and scores each text against a
reference text (the first file with every switch off, with the first --dll), by word error rate.

.venv/Scripts/python.exe -X utf8 tools/compare_wav.py <ref.wav> [<other.wav> ...] --switch gain
    [--fixed gain=on] [--dll a/tinyasr.dll --dll b/tinyasr.dll] [--exe target/release/tinyasr-ptt.exe] [--out results.md]

Each --switch NAME is run off and on (dictate.py --NAME off|on); --fixed NAME=on|off is passed to every run; each
--dll is a build of tinyasr.dll to compare (named by its folder in the table; default: the one in the settings). Every run
goes through ~/.claude/tools/sandbox-run/guarded-run.ps1 (2 GB, 120 s). Prints a table (and writes it to --out).
"""
import argparse
import itertools
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PY = ROOT / ".venv" / "Scripts" / "python.exe"
DICTATE = ROOT / "engines" / "tinyasr_ptt" / "dictate.py"
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"


def words(t: str) -> list[str]:
    return re.findall(r"[\w'’]+", t.lower())


def wer(ref: list[str], hyp: list[str]) -> float:
    d = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        prev, d[0] = d[0], i
        for j, h in enumerate(hyp, 1):
            prev, d[j] = d[j], min(d[j] + 1, d[j - 1] + 1, prev + (r != h))
    return d[-1] / max(1, len(ref))


def model_from_settings() -> str:
    import json
    cfg = ROOT / "tinyasr-ptt.json"
    model = json.loads(cfg.read_text(encoding="utf-8")).get("model", "") if cfg.exists() else ""
    return str(model if Path(model).is_absolute() else ROOT / model) if model else ""


def run(wav: Path, opts: dict, exe: Path | None = None) -> tuple[str, str]:
    """exe: the Rust program (tinyasr-ptt.exe --wav) instead of dictate.py; the model comes from the settings file."""
    if exe:
        args = [str(exe), "--wav", str(wav)]
        if model := model_from_settings():
            args += ["--model", model]
    else:
        args = [str(PY), "-X", "utf8", str(DICTATE), "--wav", str(wav)]
    for k, v in opts.items():
        args += [f"--{k}", v]
    cmd = ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", "2048", "-TimeSec", "120", "--", *args]
    out = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", env={**os.environ, "PYTHONIOENCODING": "utf-8"})
    lines = [l for l in out.stdout.splitlines() if l.strip()]
    guard = next((l for l in (out.stdout + out.stderr).splitlines() if l.startswith("guarded-run:")), "guarded-run: ?")
    timing = next((i for i, l in enumerate(lines) if l.startswith("audio=")), None)
    if out.returncode or timing is None:
        sys.exit(f"run failed ({wav.name} {opts}):\n{out.stdout}\n{out.stderr}")
    return lines[timing + 1] if timing + 1 < len(lines) and not lines[timing + 1].startswith("guarded-run:") else "", guard


def main():
    p = argparse.ArgumentParser()
    p.add_argument("wav", nargs="+", type=Path)
    p.add_argument("--switch", action="append", default=[])
    p.add_argument("--fixed", action="append", default=[])
    p.add_argument("--dll", action="append", type=Path, default=[])
    p.add_argument("--out", type=Path)
    p.add_argument("--exe", type=Path, help="tinyasr-ptt.exe --wav instead of dictate.py (no --dll then)")
    a = p.parse_args()
    exe = a.exe.resolve() if a.exe else None
    fixed = dict(x.split("=", 1) for x in a.fixed)
    dlls = [{"dll": str(d.resolve())} for d in a.dll] or [{}]
    ref_text, _ = run(a.wav[0], {**fixed, **dlls[0], **{k: "off" for k in a.switch}}, exe)
    ref = words(ref_text)
    rows = ["| file | dll | " + " | ".join(a.switch) + " | WER vs reference | peak MB | text |",
            "|" + "---|" * (len(a.switch) + 5)]
    for wav in a.wav:
        for combo in itertools.product(["off", "on"], repeat=len(a.switch)):
            for dll in dlls:
                opts = {**fixed, **dll, **dict(zip(a.switch, combo))}
                text, guard = run(wav, opts, exe)
                peak = re.search(r"mem_peak_mb=(\d+)", guard)
                name = Path(dll["dll"]).parent.name if dll else ("exe" if exe else "settings")
                row = (f"| {wav.name} | {name} | " + " | ".join(combo)
                       + f" | {wer(ref, words(text)):.0%} | {peak.group(1) if peak else '?'} | {text} |")
                rows.append(row)
                print(row, flush=True)
    table = "\n".join(rows)
    print(f"\nreference ({a.wav[0].name}, switches off): {ref_text}\n\n{table}")
    if a.out:
        a.out.write_text(f"reference ({a.wav[0].name}, switches off): {ref_text}\n\n{table}\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
