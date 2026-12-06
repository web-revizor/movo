"""Runs the dictation's recognition (movo.exe --wav) on WAV files with switches on / off and scores each text
against a reference text (the first file with every switch off), by word error rate.

python -X utf8 tools/compare_wav.py <ref.wav> [<other.wav> ...] --switch gain [--fixed gain=on]
    [--exe target/release/movo.exe] [--out results.md]

Each --switch NAME is run off and on (--NAME off|on); --fixed NAME=on|off is passed to every run; the model comes from
the settings file. Every run goes through ~/.claude/tools/sandbox-run/guarded-run.ps1 (2 GB, 120 s). Prints a table
(and writes it to --out).
"""
import argparse
import itertools
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "movo.exe"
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
    cfg = ROOT / "movo.json"
    model = json.loads(cfg.read_text(encoding="utf-8")).get("model", "") if cfg.exists() else ""
    return str(model if Path(model).is_absolute() else ROOT / model) if model else ""


def run(wav: Path, opts: dict, exe: Path = EXE) -> tuple[str, str]:
    """movo.exe --wav; the model comes from the developer's settings file."""
    args = [str(exe), "--wav", str(wav)]
    if model := model_from_settings():
        args += ["--model", model]
    for k, v in opts.items():
        args += [f"--{k}"] if v is None else [f"--{k}", v]  # None: a switch without a value
    cmd = ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", "2048", "-TimeSec", "120", "--", *args]
    out = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
    lines = out.stdout.splitlines()
    guard = next((l for l in (out.stdout + out.stderr).splitlines() if l.startswith("guarded-run:")), "guarded-run: ?")
    timing = next((i for i, l in enumerate(lines) if l.startswith("audio=")), None)
    if out.returncode or timing is None:
        sys.exit(f"run failed ({wav.name} {opts}):\n{out.stdout}\n{out.stderr}")
    # the text: every line after the timing one (with paragraphs on it has line breaks), up to guarded-run's report
    text = [l for l in lines[timing + 1:] if not l.startswith("guarded-run:")]
    return "\n".join(text).strip(), guard


def main():
    p = argparse.ArgumentParser()
    p.add_argument("wav", nargs="+", type=Path)
    p.add_argument("--switch", action="append", default=[])
    p.add_argument("--fixed", action="append", default=[])
    p.add_argument("--out", type=Path)
    p.add_argument("--exe", type=Path, default=EXE)
    a = p.parse_args()
    exe = a.exe.resolve()
    fixed = dict(x.split("=", 1) for x in a.fixed)
    ref_text, _ = run(a.wav[0], {**fixed, **{k: "off" for k in a.switch}}, exe)
    ref = words(ref_text)
    rows = ["| file | " + " | ".join(a.switch) + " | WER vs reference | peak MB | text |",
            "|" + "---|" * (len(a.switch) + 4)]
    for wav in a.wav:
        for combo in itertools.product(["off", "on"], repeat=len(a.switch)):
            opts = {**fixed, **dict(zip(a.switch, combo))}
            text, guard = run(wav, opts, exe)
            peak = re.search(r"mem_peak_mb=(\d+)", guard)
            row = (f"| {wav.name} | " + " | ".join(combo)
                   + f" | {wer(ref, words(text)):.0%} | {peak.group(1) if peak else '?'} | {text} |")
            rows.append(row)
            print(row, flush=True)
    table = "\n".join(rows)
    print(f"\nreference ({a.wav[0].name}, switches off): {ref_text}\n\n{table}")
    if a.out:
        a.out.write_text(f"reference ({a.wav[0].name}, switches off): {ref_text}\n\n{table}\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
