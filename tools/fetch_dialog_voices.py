"""Fetches a few sentences of each Ukrainian opentts voice for the speaker-labelling test dialogs.

python -X utf8 tools/fetch_dialog_voices.py [--count 25]

Source: Hugging Face datasets speech-uk/opentts-<voice> (Apache-2.0; read speech, one person per voice), taken row by
row through the datasets-server API so only the clips needed are downloaded (about 2 MB a voice), not the 200 MB
archives. Writes samples/datasets/opentts-uk/<voice>/<row>.wav (as served: mono WAV) and <voice>/texts.tsv
(row, duration, text). Rows already there are skipped. Network only to datasets-server.huggingface.co.
"""
import argparse
import json
import sys
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "samples" / "datasets" / "opentts-uk"
VOICES = ["tetiana", "kateryna", "lada", "oleksa", "mykyta"]
API = "https://datasets-server.huggingface.co/rows"
START = 200  # past the first rows, which are short greetings in some voices


def get(url: str) -> bytes:
    with urllib.request.urlopen(url, timeout=60) as r:
        if r.status != 200:
            raise RuntimeError(f"{url}: HTTP {r.status}")
        return r.read()


def fetch(voice: str, count: int) -> int:
    d = OUT / voice
    d.mkdir(parents=True, exist_ok=True)
    q = urllib.parse.urlencode({"dataset": f"speech-uk/opentts-{voice}", "config": "default", "split": "train",
                                "offset": START, "length": count})
    rows = json.loads(get(f"{API}?{q}"))["rows"]
    lines, new = [], 0
    for r in rows:
        i, row = r["row_idx"], r["row"]
        wav = d / f"{i}.wav"
        if not wav.exists():
            wav.write_bytes(get(row["audio"][0]["src"]))
            new += 1
        lines.append(f"{i}\t{row['duration']:.2f}\t{row['transcription']}")
    (d / "texts.tsv").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return new


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--count", type=int, default=25)
    a = ap.parse_args()
    for v in VOICES:
        print(f"{v}: {fetch(v, a.count)} new", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
