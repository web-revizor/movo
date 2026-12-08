"""Recognition regression check: runs movo.exe --wav on the stored samples and compares each text with the text
saved in samples/expected.json. Not exactly deterministic: tinyasr re-decodes the open sentence within a wall-clock
budget, so on a long recording the text varies a little with the CPU load (6 % of words seen); a text passes within
MAX_WER of the saved one.

python -X utf8 tools/check_wav.py [--exe target/release/movo.exe]   check
python -X utf8 tools/check_wav.py --update   save the current texts as expected (after a deliberate change of model,
                                             engine or settings; say why in the README)

Each run goes through guarded-run.ps1 (compare_wav.run). A text further than MAX_WER fails with both texts.
"""
import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare_wav import EXE, ROOT, run, wer, words  # noqa: E402

EXPECTED = ROOT / "samples" / "expected.json"
MAX_WER = 0.10
CASES = [  # (sample, --wav options)
    ("samples/tg-crop-12-32.wav", {"gain": "off"}),
    ("samples/tg-crop-12-32-quiet26.wav", {"gain": "on"}),
    ("samples/tg-2026-12-03.wav", {"gain": "on"}),
    ("samples/tg-crop-12-32-48k.wav", {"gain": "off"}),  # microphone rate: goes through the resampler
    ("samples/tg-2026-12-03.wav", {"gain": "on", "paragraphs": "on"}),  # a long text gets a paragraph break
    # two languages on Ukrainian speech: the first sentence has an English name early ("Клод") and once came out as
    # English gibberish; with English listed first, a bonus for the first language turned whole sentences English.
    # The text must stay Ukrainian (checked by its first word's script too, not only by WER). Fed in real time with
    # the estimated clock, as from the microphone and the same on every run.
    ("samples/tg-2026-12-03.wav", {"gain": "on", "lang": "uk,en", "realtime": None, "clock": "estimated"}),
    ("samples/tg-2026-12-03.wav", {"gain": "on", "lang": "en,uk", "realtime": None, "clock": "estimated"}),
    # a short dictation from the microphone (3 s, 48 kHz): by the mean confidence of the written tokens alone the
    # English guess "Yeah, I hope it could achieve the power banker." beat the Ukrainian text at the last re-decode
    ("samples/live-powerbank-48k.wav", {"gain": "on", "lang": "uk,en", "beam": "8", "realtime": None, "clock": "estimated"}),
    ("samples/live-powerbank-48k.wav", {"gain": "on", "lang": "en,uk", "beam": "8", "realtime": None, "clock": "estimated"}),
]


def main_language_kept(opts: dict, text: str) -> bool:
    """Ukrainian speech recognized among several languages starts in Cyrillic."""
    if "," not in opts.get("lang", ""):
        return True
    first = next((w for w in text.split() if any(c.isalpha() for c in w)), "")
    return any("Ѐ" <= c <= "ӿ" for c in first)


def key(wav: str, opts: dict) -> str:
    return wav + "".join(f" --{k}" if v is None else f" --{k} {v}" for k, v in opts.items())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--update", action="store_true")
    p.add_argument("--exe", type=Path, default=EXE)
    a = p.parse_args()
    if not EXPECTED.exists() and not a.update:
        print("SKIP recognition regression: samples/ (private recordings and their texts) is not in this clone")
        return
    expected = json.loads(EXPECTED.read_text(encoding="utf-8")) if EXPECTED.exists() else {}
    got, failed = {}, []
    for wav, opts in CASES:
        k = key(wav, opts)
        text, guard = run(ROOT / wav, opts, a.exe.resolve())
        got[k] = text
        if a.update:
            print(f"saved  {k}: {text}")
        elif k not in expected:
            failed.append(k)
            print(f"FAIL {k}: no expected text (run with --update)")
        elif not main_language_kept(opts, text):
            failed.append(k)
            print(f"FAIL {k}: does not start in Ukrainian\n  {text}")
        elif opts.get("paragraphs") == "on" and "\n" not in text:
            failed.append(k)
            print(f"FAIL {k}: no line or paragraph break in\n  {text}")
        elif (e := wer(words(expected[k]), words(text))) <= MAX_WER:
            print(f"PASS {k}: WER {e:.0%} vs saved  [{guard}]")
        else:
            failed.append(k)
            print(f"FAIL {k}: WER {e:.0%} vs saved (max {MAX_WER:.0%})\n  expected: {expected[k]}\n  got:      {text}")
    if a.update:
        EXPECTED.write_text(json.dumps(got, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
        json.loads(EXPECTED.read_text(encoding="utf-8"))
        return
    print("all passed" if not failed else f"FAILED: {failed}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
