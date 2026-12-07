"""Builds a test call with known speakers, for checking speaker labels on conversation recordings.

python -X utf8 tools/make_dialog.py [--name uk-mixed] [--others tetiana,oleksa,kateryna] [--turns 40] [--seed 1]
    [--from 0]

«Я» is the user's own voice (sentences cut at pauses from samples/tg-2026-12-03.wav); the other speakers are opentts
voices fetched by tools/fetch_dialog_voices.py; every clip is trimmed of leading and trailing silence, so the
truth marks speech only. Turns go in a seeded random order (never the same speaker twice in a
row), with gaps of 0.2-1.0 s and some overlaps of 0.3-0.8 s. Each clip is brought to a similar loudness (±3 dB). The
others' sound goes through a call path (300-3400 Hz band, Opus at 16 kbit/s and back), as a call app plays it.

Writes samples/dialog/<name>/ (git-ignored, like all samples): me.wav (the microphone stream: «Я» only),
them.wav (the PC's sound: the others only), mix.wav (both), all 16 kHz mono 16-bit, and truth.rttm (who speaks when,
RTTM as VoxConverse writes it; speaker names: me and the voice names), truth.tsv (start, duration, speaker, text per
turn; text empty for me). --echo <dB> adds the others' sound into me.wav at that level, 50 ms late (speakers heard by
the microphone). --from <n>: the others' sentences start at each voice's n-th clip (in file order), so a new
call can have sentences no other call has. Needs ffmpeg on PATH.
"""
import argparse
import array
import math
import random
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RATE = 16000
ME_SRC = ROOT / "samples" / "tg-2026-12-03.wav"
VOICES = ROOT / "samples" / "datasets" / "opentts-uk"
TARGET_RMS = 3000.0  # of 16-bit samples, about -21 dBFS


def load(path: Path) -> array.array:
    raw = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-ac", "1", "-ar", str(RATE), "-f", "s16le", "-"],
                         check=True, capture_output=True).stdout
    a = array.array("h")
    a.frombytes(raw)
    return a


def save(path: Path, x: list[float]):
    a = array.array("h", (max(-32768, min(32767, int(v))) for v in x))
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(RATE), "-ac", "1", "-i", "-", str(path)],
                   input=a.tobytes(), check=True)


def call_path(x: list[float]) -> list[float]:
    with tempfile.TemporaryDirectory() as t:
        src, enc = Path(t) / "in.wav", Path(t) / "call.ogg"
        save(src, x)
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(src), "-af", "highpass=f=300,lowpass=f=3400",
                        "-c:a", "libopus", "-b:a", "16k", str(enc)], check=True)
        y = load(enc)
    return [float(v) for v in y[:len(x)]] + [0.0] * max(0, len(x) - len(y))


def rms(x) -> float:
    return math.sqrt(sum(v * v for v in x) / len(x)) if len(x) else 0.0


def pieces_at_pauses(x: array.array, min_s=1.5, max_s=7.0, pause_s=0.3) -> list[array.array]:
    """Cuts speech into pieces at pauses (20 ms frames quieter than a fifth of the median frame level)."""
    hop = RATE // 50
    levels = [rms(x[i:i + hop]) for i in range(0, len(x) - hop, hop)]
    floor = sorted(levels)[len(levels) // 2] / 5
    quiet = [lv < floor for lv in levels]
    out, start, run = [], None, 0
    for i, q in enumerate(quiet + [True] * int(pause_s * 50 + 1)):
        if not q and start is None:
            start, run = i, 0
        elif q and start is not None:
            run += 1
            long_enough = (i - start) * hop >= min_s * RATE
            if (run >= pause_s * 50 and long_enough) or (i - start) * hop >= max_s * RATE:
                end = i - run + 1
                if (end - start) * hop >= min_s * RATE:
                    out.append(x[start * hop:end * hop])
                start = None
        elif not q:
            run = 0
    return out


def trim(x: array.array, margin_s: float = 0.05) -> array.array:
    """Drops leading and trailing silence (20 ms frames under 5 % of the loudest frame), keeping a small margin."""
    hop = RATE // 50
    levels = [rms(x[i:i + hop]) for i in range(0, len(x), hop)]
    if not levels:
        return x
    loud = [i for i, lv in enumerate(levels) if lv >= max(levels) * 0.05]
    m = int(margin_s * RATE)
    return x[max(0, loud[0] * hop - m):min(len(x), (loud[-1] + 1) * hop + m)]


def level(x, gain_db: float) -> list[float]:
    k = TARGET_RMS / max(rms(x), 1.0) * 10 ** (gain_db / 20)
    return [v * k for v in x]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", default="uk-mixed")
    ap.add_argument("--others", default="tetiana,oleksa,kateryna")
    ap.add_argument("--turns", type=int, default=40)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--from", dest="start", type=int, default=0, help="the others' first clip (file order)")
    ap.add_argument("--echo", type=float, help="add the others' sound into me.wav at this level in dB, 50 ms late")
    a = ap.parse_args()
    rnd = random.Random(a.seed)
    others = [o.strip() for o in a.others.split(",") if o.strip()]
    clips: dict[str, list] = {"me": [trim(p) for p in pieces_at_pauses(load(ME_SRC))]}
    texts: dict[str, list] = {}
    for o in others:
        files = sorted((VOICES / o).glob("*.wav"))
        if not files:
            print(f"no clips for {o}: run tools/fetch_dialog_voices.py first", file=sys.stderr)
            return 1
        clips[o] = [trim(load(f)) for f in files]
        said = dict(line.split("\t")[0::2] for line in (VOICES / o / "texts.tsv").read_text(encoding="utf-8").splitlines())
        texts[o] = [said.get(f.stem, "").strip() for f in files]
    rnd.shuffle(clips["me"])
    used = {k: 0 for k in clips}
    speakers = list(clips)
    turns, last = [], None
    for _ in range(a.turns):
        s = rnd.choice([k for k in speakers if k != last])
        k = (used[s] + (a.start if s != "me" else 0)) % len(clips[s])
        c = clips[s][k]
        used[s] += 1
        turns.append((s, level(c, rnd.uniform(-3, 3)), texts[s][k] if s in texts else ""))
        last = s

    me, them, rttm, tsv, t = [], [], [], [], int(0.5 * RATE)
    for s, x, said in turns:
        start = max(0, t)
        buf = me if s == "me" else them
        need = start + len(x)
        for b in (me, them):
            if len(b) < need:
                b.extend([0.0] * (need - len(b)))
        for i, v in enumerate(x):
            buf[start + i] += v
        rttm.append(f"SPEAKER {a.name} 1 {start / RATE:.3f} {len(x) / RATE:.3f} <NA> <NA> {s} <NA> <NA>")
        tsv.append(f"{start / RATE:.3f}\t{len(x) / RATE:.3f}\t{s}\t{said}")
        overlap = rnd.random() < 0.15
        t = need - int(rnd.uniform(0.3, 0.8) * RATE) if overlap else need + int(rnd.uniform(0.2, 1.0) * RATE)
    tail = int(0.5 * RATE)
    me.extend([0.0] * tail)
    them.extend([0.0] * tail)
    them = call_path(them)
    if a.echo is not None:
        k, lag = 10 ** (a.echo / 20), int(0.05 * RATE)
        for i in range(lag, len(me)):
            me[i] += them[i - lag] * k

    out = ROOT / "samples" / "dialog" / a.name
    out.mkdir(parents=True, exist_ok=True)
    save(out / "me.wav", me)
    save(out / "them.wav", them)
    save(out / "mix.wav", [p + q for p, q in zip(me, them)])
    (out / "truth.rttm").write_text("\n".join(rttm) + "\n", encoding="utf-8", newline="\n")
    (out / "truth.tsv").write_text("\n".join(tsv) + "\n", encoding="utf-8", newline="\n")
    talk = {s: round(sum(len(x) for k, x, _ in turns if k == s) / RATE, 1) for s in speakers}
    print(f"{out}: {len(me) / RATE:.1f} s, {len(turns)} turns, seconds per speaker {talk}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
