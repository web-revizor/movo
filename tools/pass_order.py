"""Two orders of a record's clean pass on the other side of calls: recognizing each speaker turn ("turns", as Movo
does) against recognizing whole speech runs and giving each word to the speaker at its time ("phrases").

python -X utf8 tools/pass_order.py [--out <dir>] [--speakers N] [--truth-speakers] [--threshold 0.75] [--lang uk]
    [--tinyasr <tzf>] <dialog or record folder> ...

Runs target/release/examples/pass_order.exe (`cargo build --release -p diarize --example pass_order`) on the folder's
them.wav under guarded-run.ps1. With truth.tsv: WER, and the share of rightly recognized words given to the right
speaker (voices matched the best way). Without it: counts only (lines, lines of 1-2 words, words per voice).
--truth-speakers tells the right number of voices. <out>/<folder>.jsonl holds the texts (default: dev-docs/results/pass-order).
"""
import argparse
import difflib
import itertools
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from asr_compare import edits  # noqa: E402
from check_record import words  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
MODES = ("turns", "phrases")


def right_speaker(ref: list[tuple[str, str]], hyp: list[tuple[str, int]]) -> tuple[int, int]:
    """(words with the right speaker, words matched)."""
    pairs = Counter()
    blocks = difflib.SequenceMatcher(None, [w for w, _ in ref], [w for w, _ in hyp], False).get_matching_blocks()
    for i, j, n in blocks:
        for k in range(n):
            pairs[ref[i + k][1], hyp[j + k][1]] += 1
    names, ids = sorted({a for a, _ in pairs}), sorted({b for _, b in pairs})
    ids += [None] * (len(names) - len(ids))
    best = max((sum(pairs[a, b] for a, b in zip(names, p)) for p in itertools.permutations(ids, len(names))), default=0)
    return best, sum(pairs.values())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("folders", nargs="+", type=Path)
    p.add_argument("--out", type=Path, default=ROOT / "dev-docs" / "results" / "pass-order")
    p.add_argument("--tinyasr", default=str(ROOT / "models" / "en-ru-uk.tzf"))
    p.add_argument("--speakers", type=int, default=0)
    p.add_argument("--truth-speakers", action="store_true")
    p.add_argument("--threshold", type=float, default=0.75)
    p.add_argument("--lang", default="uk")
    a = p.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    total = {m: Counter() for m in MODES}
    for f in a.folders:
        truth = []
        if (f / "truth.tsv").exists():
            rows = [ln.split("\t") for ln in (f / "truth.tsv").read_text(encoding="utf-8").splitlines()]
            truth = [(w, r[2]) for r in rows if len(r) >= 4 and r[2] != "me" for w in words(r[3])]
        voices = len({s for _, s in truth}) if a.truth_speakers else a.speakers
        models = ROOT / "models" / "diarize"
        cmd = ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", "4096", "-TimeSec", "1500", "--",
               str(ROOT / "target/release/examples/pass_order.exe"), str(f / "them.wav"), "--tinyasr", a.tinyasr,
               "--seg", str(models / "segmentation.onnx"), "--emb", str(models / "3dspeaker-campp-vox.onnx"),
               "--threshold", str(a.threshold), "--speakers", str(voices), "--lang", a.lang]
        r = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8")
        lines = [ln for ln in r.stdout.splitlines() if ln.startswith("{")]
        if r.returncode or not lines:
            sys.exit(f"{f}: exit {r.returncode}\n{r.stderr[-600:]}")
        with open(a.out / f"{f.name}.jsonl", "w", encoding="utf-8", newline="\n") as o:
            o.write("\n".join(lines) + "\n")
        rows = [json.loads(ln) for ln in lines]
        print(f"\n{f.name}  " + ", ".join(ln for ln in r.stderr.splitlines() if ln.endswith(" s")))
        for m in MODES:
            mine = sorted((x for x in rows if x["mode"] == m), key=lambda x: x["start"])
            hyp = [(w, x["speaker"]) for x in mine for w in words(x["text"])]
            short = sum(len(words(x["text"])) <= 2 for x in mine)
            s = f"  {m:8} lines {len(mine):4}  of 1-2 words {short:4}  words by voice {dict(Counter(v for _, v in hyp))}"
            if truth:
                e = edits([w for w, _ in truth], [w for w, _ in hyp])
                ok, n = right_speaker(truth, hyp)
                total[m].update(e=e, ref=len(truth), ok=ok, n=n)
                s += f"  WER {e / len(truth):.3f}  right speaker {ok / max(n, 1):.3f}"
            print(s)
    for m, t in total.items():
        if t["ref"]:
            print(f"all {m:8} WER {t['e'] / t['ref']:.3f}  right speaker {t['ok'] / t['n']:.3f}  ({t['ref']} words)")


if __name__ == "__main__":
    main()
