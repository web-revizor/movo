"""Scores recognition speeds (beam widths) on read Ukrainian sentences with known texts, and shows what each beam
writes for real speech without a reference.

python -X utf8 tools/beam_wer.py [--beam 2 --beam 4 ...] [--voice lada ... | --no-voices] [--real samples/x.wav ...]
    [--exe target/release/movo.exe] [--out results.md]

Each voice of samples/datasets/opentts-uk (25 sentences, texts.tsv) is joined into one temporary WAV with 0.9 s of
silence between sentences and run once per beam through `movo.exe --wav --clock estimated` (offline: the same audio
always gives the same text), so the score is the word error rate of the whole joined text against the joined
reference. Time is the run's wall time from guarded-run (model load included). --real files are run per beam too;
their texts are printed for reading by eye. Runs go through compare_wav.run (guarded-run, 2 GB, 120 s).
"""
import argparse
import re
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare_wav import ROOT, run, wer, words  # noqa: E402

DATA = ROOT / "samples" / "datasets" / "opentts-uk"
GAP_S = 0.9


def joined(voice: Path, dest: Path) -> str:
    """Joins the voice's sentences into `dest`; returns the joined reference text."""
    rows = [l.split("\t") for l in (voice / "texts.tsv").read_text(encoding="utf-8").splitlines() if l.strip()]
    with wave.open(str(voice / f"{rows[0][0]}.wav")) as w:
        params = w.getparams()
    gap = b"\0" * int(params.framerate * GAP_S) * params.sampwidth * params.nchannels
    with wave.open(str(dest), "wb") as out:
        out.setparams(params)
        for name, *_ in rows:
            with wave.open(str(voice / f"{name}.wav")) as w:
                assert w.getparams()[:3] == params[:3], f"{name}.wav differs in format"
                out.writeframes(w.readframes(w.getnframes()) + gap)
    return " ".join(r[-1] for r in rows)


def seconds(guard: str) -> float:
    m = re.search(r"time=([\d.]+)s", guard)
    return float(m.group(1)) if m else float("nan")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--beam", action="append", type=int)
    p.add_argument("--voice", action="append")
    p.add_argument("--real", action="append", type=Path, default=[])
    p.add_argument("--no-voices", action="store_true", help="only the --real files")
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "movo.exe")
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    beams = a.beam or [2, 4, 6, 8]
    voices = [] if a.no_voices else a.voice or sorted(d.name for d in DATA.iterdir() if (d / "texts.tsv").is_file())
    opts = lambda b: {"beam": str(b), "clock": "estimated", "lang": "uk", "gain": "on"}  # noqa: E731
    out = [f"exe: {a.exe}", "", "| voice | " + " | ".join(f"beam {b} WER / s" for b in beams) + " |",
           "|---|" + "---|" * len(beams)]
    total = {b: [0.0, 0, 0.0] for b in beams}  # errors, reference words, seconds
    with tempfile.TemporaryDirectory() as tmp:
        for v in voices:
            wav = Path(tmp) / f"{v}.wav"
            ref = words(joined(DATA / v, wav))
            cells = []
            for b in beams:
                text, guard = run(wav, opts(b), a.exe)
                e, s = wer(ref, words(text)), seconds(guard)
                total[b][0] += e * len(ref)
                total[b][1] += len(ref)
                total[b][2] += s
                cells.append(f"{e:.1%} / {s:.1f}")
            out.append(f"| {v} | " + " | ".join(cells) + " |")
            print(out[-1], flush=True)
    if not voices:
        out = out[:1]
    else:
        out.append("| **all** | " + " | ".join(f"**{t[0] / max(1, t[1]):.1%}** / {t[2]:.1f}" for t in total.values()) + " |")
    for f in a.real:
        out += ["", f"### {f.name}", ""]
        for b in beams:
            text, guard = run(f, opts(b), a.exe)
            out.append(f"- beam {b} ({seconds(guard):.1f} s): {text}")
            print(f"{f.name} beam {b} done", flush=True)
    report = "\n".join(out)
    print(report)
    if a.out:
        a.out.write_text(report + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
