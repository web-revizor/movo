"""Compares builds of movo.exe on recordings that mix Ukrainian and English: which build keeps each part in its own
language and words.

python -X utf8 tools/lang_ab.py --exe now=target/release/movo.exe --exe old=<other movo.exe> [--out results.md]

Each case joins parts with 0.9 s of silence into a temporary WAV: the stored Ukrainian recordings (samples/) and
English sentences spoken by the Windows voice (System.Speech, made once into samples/en/). The reference text of a
part is what the first --exe writes for that part alone in its own single language (no language choice involved);
a case's reference is its parts' texts joined. Every case runs with --lang uk,en and en,uk, offline with the estimated
clock (the same audio always gives the same text). Scores: WER against the reference, and the share of words written
in the other script (Latin inside a Ukrainian part or Cyrillic inside an English one, counted over the whole text
against the reference's mix). Runs go through compare_wav.run (guarded-run). Prints a table; --out writes it too.
"""
import argparse
import array
import subprocess
import sys
import tempfile
import wave
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare_wav import ROOT, run, wer, words  # noqa: E402

RATE = 16000
EN = {  # spoken by Microsoft Zira
    "en1": "I pushed the new build to the test server this morning, and the installer works fine now.",
    "en2": "Please check the settings window and tell me if the pill looks right on your screen.",
    "en3": "Thanks.",
}
UK_LONG = "samples/tg-2026-12-03.wav"  # 46 s of Ukrainian with English names and terms inside
UK_SHORT = "samples/tg-crop-12-32.wav"  # 20 s of Ukrainian
CASES = [
    ("uk long", [UK_LONG]),
    ("uk short", [UK_SHORT]),
    ("en", ["en1", "en2"]),
    ("en word, then uk", ["en3", UK_LONG]),
    ("en, then uk", ["en1", UK_SHORT]),
    ("uk, then en", [UK_SHORT, "en1"]),
    ("uk, en, uk", [UK_SHORT, "en2", UK_SHORT]),
]
LANGS = ["uk,en", "en,uk"]


def part_path(part: str) -> Path:
    return ROOT / "samples" / "en" / f"{part}.wav" if part in EN else ROOT / part


def make_english():
    out = ROOT / "samples" / "en"
    missing = [k for k in EN if not (out / f"{k}.wav").exists()]
    if not missing:
        return
    out.mkdir(parents=True, exist_ok=True)
    for k in missing:
        script = (
            "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; "
            "$s.SelectVoice('Microsoft Zira Desktop'); "
            "$f = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, "
            "[System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono); "
            f"$s.SetOutputToWaveFile('{out / (k + '.wav')}', $f); $s.Speak('{EN[k]}'); $s.Dispose()"
        )
        subprocess.run(["pwsh", "-NoProfile", "-Command", script], check=True)


def read(p: Path) -> array.array:
    with wave.open(str(p), "rb") as w:
        ch, rate, n = w.getnchannels(), w.getframerate(), w.getnframes()
        a = array.array("h", w.readframes(n))
    if ch > 1:
        a = array.array("h", (sum(a[i:i + ch]) // ch for i in range(0, len(a), ch)))
    if rate != RATE:
        k = rate / RATE
        a = array.array("h", (a[int(i * k)] for i in range(int(len(a) / k))))
    return a


def join(parts: list[str], dest: Path):
    out, gap = array.array("h"), array.array("h", [0] * int(RATE * 0.9))
    for p in parts:
        out.extend(read(part_path(p)))
        out.extend(gap)
    with wave.open(str(dest), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(out.tobytes())


def cyrillic(w: str) -> bool:
    return any("Ѐ" <= c <= "ӿ" for c in w)


def script_share(ref: list[str], hyp: list[str]) -> float:
    """How far the share of Cyrillic words is from the reference's, as a share of all words."""
    if not hyp:
        return 1.0
    return abs(sum(map(cyrillic, hyp)) / len(hyp) - sum(map(cyrillic, ref)) / max(1, len(ref)))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--exe", action="append", required=True, help="NAME=path; the first one also makes the references")
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    exes = [(n, Path(x).resolve()) for n, x in (e.split("=", 1) for e in a.exe)]
    if not (ROOT / UK_LONG).exists():
        sys.exit("samples/ (private recordings) is not in this clone")
    make_english()
    base = {"gain": "on", "clock": "estimated"}
    refs = {}
    for part in {p for _, parts in CASES for p in parts}:
        text, _ = run(part_path(part), {**base, "lang": "en" if part in EN else "uk"}, exes[0][1])
        refs[part] = text
    rows = ["| case | langs | " + " | ".join(f"{n}: WER / other script" for n, _ in exes) + " |",
            "|---|---|" + "---|" * len(exes)]
    totals = {n: [0.0, 0.0] for n, _ in exes}
    texts = []
    with tempfile.TemporaryDirectory(prefix="movo-lang-ab-") as tmp:
        for name, parts in CASES:
            wav = Path(tmp) / "case.wav"
            join(parts, wav)
            ref = words(" ".join(refs[p] for p in parts))
            for langs in LANGS:
                cells = []
                for n, exe in exes:
                    text, _ = run(wav, {**base, "lang": langs}, exe)
                    hyp = words(text)
                    e, s = wer(ref, hyp), script_share(ref, hyp)
                    totals[n][0] += e
                    totals[n][1] += s
                    cells.append(f"{e:.0%} / {s:.0%}")
                    texts.append(f"- {name}, {langs}, {n}: {text}")
                rows.append(f"| {name} | {langs} | " + " | ".join(cells) + " |")
                print(rows[-1], flush=True)
    k = len(CASES) * len(LANGS)
    rows.append("| **mean** | | " + " | ".join(f"**{totals[n][0] / k:.1%} / {totals[n][1] / k:.1%}**" for n, _ in exes) + " |")
    table = "\n".join(rows)
    print(rows[-1])
    if a.out:
        a.out.write_text(table + "\n\nTexts:\n\n" + "\n".join(texts) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
