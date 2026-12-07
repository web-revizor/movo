"""WER of each recognizer and of their word vote (ROVER) on the other side of test calls.

python -X utf8 tools/asr_compare.py <dialog dir> <asr_compare.jsonl> [<dialog dir> <jsonl> ...]

The .jsonl comes from `cargo run --release -p diarize --example asr_compare` (one line of truth.tsv per object, one
object per model). Prints per call and over all calls: WER of each model, of the vote of all models (ties go to the
first model, tinyasr; two models alone always tie, so a vote needs three), the oracle (best model per line: the bound a per-line chooser could reach) and recognition seconds.
Words are compared lower-case without punctuation and apostrophes (as tools/check_record.py).
"""
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_record import words  # noqa: E402

GAP = None


def edits(ref: list[str], hyp: list[str]) -> int:
    prev = list(range(len(hyp) + 1))
    for i, a in enumerate(ref):
        cur = [i + 1] + [0] * len(hyp)
        for j, b in enumerate(hyp):
            cur[j + 1] = min(prev[j + 1] + 1, cur[j] + 1, prev[j] + (a != b))
        prev = cur
    return prev[-1]


def align(net: list[list], hyp: list[str]) -> list[list]:
    """Adds hyp as one more column to a word network (rows = slots, one entry per system, GAP = no word)."""
    n = len(net[0]) if net else 0

    def cost(slot, w):
        ws = [x for x in slot if x is not GAP]
        if w is GAP:
            return 1 if ws else 0
        return 0 if w in ws else 1

    m, k = len(net), len(hyp)
    d = [[0] * (k + 1) for _ in range(m + 1)]
    for i in range(1, m + 1):
        d[i][0] = d[i - 1][0] + cost(net[i - 1], GAP)
    for j in range(1, k + 1):
        d[0][j] = j
    for i in range(1, m + 1):
        for j in range(1, k + 1):
            d[i][j] = min(d[i - 1][j - 1] + cost(net[i - 1], hyp[j - 1]), d[i - 1][j] + cost(net[i - 1], GAP), d[i][j - 1] + 1)
    out, i, j = [], m, k
    while i > 0 or j > 0:
        if i > 0 and j > 0 and d[i][j] == d[i - 1][j - 1] + cost(net[i - 1], hyp[j - 1]):
            out.append(net[i - 1] + [hyp[j - 1]])
            i, j = i - 1, j - 1
        elif i > 0 and d[i][j] == d[i - 1][j] + cost(net[i - 1], GAP):
            out.append(net[i - 1] + [GAP])
            i -= 1
        else:
            out.append([GAP] * n + [hyp[j - 1]])
            j -= 1
    return out[::-1]


def vote(hyps: list[list[str]]) -> list[str]:
    """ROVER by word count per slot; a tie goes to the first system's choice (its word or its gap)."""
    net = [[w] for w in hyps[0]]
    for h in hyps[1:]:
        net = align(net, h)
    out = []
    for slot in net:
        counts: dict = {}
        for w in slot:
            counts[w] = counts.get(w, 0) + 1
        best = max(counts.values())
        pick = slot[0] if counts[slot[0]] == best else next(w for w in slot if counts[w] == best)
        if pick is not GAP:
            out.append(pick)
    return out


def load(dialog: Path, jsonl: Path):
    truth = [l.split("\t") for l in dialog.joinpath("truth.tsv").read_text(encoding="utf-8").splitlines()]
    refs = [words(f[3]) for f in truth if len(f) >= 4 and f[2] != "me"]
    hyp: dict[str, dict[int, list[str]]] = {}
    secs: dict[str, float] = {}
    for line in jsonl.read_text(encoding="utf-8").splitlines():
        o = json.loads(line)
        hyp.setdefault(o["model"], {})[o["line"]] = words(o["text"])
        secs[o["model"]] = secs.get(o["model"], 0.0) + o["secs"]
    return refs, hyp, secs


def score(refs, hyp) -> dict[str, tuple[int, int]]:
    models = list(hyp)
    n = len(refs)
    sys_ = {m: [hyp[m].get(i, []) for i in range(n)] for m in models}
    if len(models) >= 3:
        sys_["vote:all"] = [vote([sys_[m][i] for m in models]) for i in range(n)]
    sys_["oracle"] = [min((sys_[m][i] for m in models), key=lambda h: edits(refs[i], h)) for i in range(n)]
    total = sum(len(r) for r in refs)
    return {k: (sum(edits(refs[i], v[i]) for i in range(n)), total) for k, v in sys_.items()}


def main() -> int:
    a = sys.argv[1:]
    if len(a) < 2 or len(a) % 2:
        print(__doc__)
        return 2
    sums: dict[str, list[int]] = {}
    times: dict[str, float] = {}
    audio = 0.0
    print("| call | " + " | ".join(["system", "WER", "errors / words"]) + " |\n|---|---|---|---|")
    for dialog, jsonl in zip(a[::2], a[1::2]):
        refs, hyp, secs = load(Path(dialog), Path(jsonl))
        for line in Path(jsonl).read_text(encoding="utf-8").splitlines():
            o = json.loads(line)
            if o["model"] == next(iter(hyp)):
                audio += o["dur"]
        for k, (e, t) in score(refs, hyp).items():
            print(f"| {Path(dialog).name} | {k} | {e / t:.3f} | {e} / {t} |")
            s = sums.setdefault(k, [0, 0])
            s[0] += e
            s[1] += t
        for m, v in secs.items():
            times[m] = times.get(m, 0.0) + v
    print("\n### All calls\n\n| system | WER |\n|---|---|")
    for k, (e, t) in sums.items():
        print(f"| {k} | {e / t:.3f} |")
    print(f"\n### Recognition time ({audio:.0f} s of speech)\n\n| model | seconds | x real time |\n|---|---|---|")
    for m, v in times.items():
        print(f"| {m} | {v:.1f} | {v / audio:.3f} |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
