"""Scores a finished record against the test call it was made from.

python -X utf8 tools/check_record.py <dialog dir> <record dir> [--json]

<dialog dir> is a folder written by tools/make_dialog.py (truth.rttm, truth.tsv); <record dir> holds the record.md that
`movo --record` wrote for that call's me.wav / them.wav. Prints:
- DER of the other side: every line not by «Я» runs until the next line's start (the last one until the end of the
  truth), its name is the speaker; scored against truth.rttm without «me» (collar 0.25 s, check_diarize). Line times
  are whole seconds, so DER here is a little worse than the diarizer's own.
- WER of the other side's text: their lines joined in order against truth.tsv's texts in order.
- echo: how many of the others' sentences show up in a «Я» line: 60 % of the sentence's words of 4+ letters (at least
  2 such words) found in one «Я» line; short words (а, не, що) match by chance.
Exit 1 when an echo is found.
"""
import argparse
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_diarize import der, read_rttm  # noqa: E402

LINE = re.compile(r"^`(\d\d):(\d\d):(\d\d)` \*\*(.+?):\*\* (.*)$")
ME = "Я"


def words(t: str) -> list[str]:
    t = re.sub(r"['’ʼ`]", "", t.lower())
    return [w for w in re.split(r"[^\w]+|\d+|_", t) if w]


def wer(ref: list[str], hyp: list[str]) -> float:
    prev = list(range(len(hyp) + 1))
    for i, a in enumerate(ref):
        cur = [i + 1] + [0] * len(hyp)
        for j, b in enumerate(hyp):
            cur[j + 1] = min(prev[j + 1] + 1, cur[j] + 1, prev[j] + (a != b))
        prev = cur
    return prev[-1] / max(len(ref), 1)


def read_record(path: Path) -> list[tuple[float, str, str]]:
    out = []
    for line in path.read_text(encoding="utf-8").splitlines():
        m = LINE.match(line)
        if m:
            h, mi, s, who, text = m.groups()
            out.append((int(h) * 3600 + int(mi) * 60 + int(s), who, text))
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("dialog")
    ap.add_argument("record")
    ap.add_argument("--json", action="store_true")
    a = ap.parse_args()
    dialog, record = Path(a.dialog), Path(a.record)
    lines = read_record(record / "record.md")
    ref = [t for t in read_rttm(str(dialog / "truth.rttm")) if t[2] != "me"]
    end = max((t[1] for t in read_rttm(str(dialog / "truth.rttm"))), default=0.0)

    hyp = []
    for i, (start, who, _) in enumerate(lines):
        if who == ME:
            continue
        stop = lines[i + 1][0] if i + 1 < len(lines) else end
        if stop > start:
            hyp.append((float(start), float(stop), who))
    scores = der(ref, hyp, 0.25)

    truth = [row.split("\t") for row in (dialog / "truth.tsv").read_text(encoding="utf-8").splitlines() if row]
    said = [r[3] for r in sorted(truth, key=lambda r: float(r[0])) if r[2] != "me"]
    theirs_ref = [w for t in said for w in words(t)]
    theirs_hyp = [w for _, who, t in lines if who != ME for w in words(t)]
    text_wer = wer(theirs_ref, theirs_hyp)

    mine = [set(words(t)) for _, who, t in lines if who == ME]
    echoes = []
    for sentence in said:
        w = [x for x in words(sentence) if len(x) >= 4]
        if len(w) >= 2 and any(sum(x in m for x in w) >= 0.6 * len(w) for m in mine):
            echoes.append(sentence)

    result = {"der": scores["der"], "missed": scores["missed"], "false_alarm": scores["false_alarm"],
              "confusion": scores["confusion"], "speakers_found": scores["speakers_hyp"],
              "speakers_true": scores["speakers_ref"], "wer_them": text_wer, "lines": len(lines),
              "me_lines": len(mine), "echoes": len(echoes)}
    if a.json:
        print(json.dumps(result, ensure_ascii=False))
    else:
        print(f"{record.name}: DER {result['der']:.3f} (missed {result['missed']:.3f}, false alarm "
              f"{result['false_alarm']:.3f}, confusion {result['confusion']:.3f}), speakers "
              f"{result['speakers_found']} / {result['speakers_true']}, WER «Вони» {text_wer:.3f}, "
              f"{len(lines)} lines ({len(mine)} «Я»), echoes {len(echoes)}")
        for e in echoes:
            print(f"  echo: {e}")
    return 1 if echoes else 0


if __name__ == "__main__":
    sys.exit(main())
