"""Recognition regression check: runs dictate.py --wav on the stored samples and compares each text with the text
saved in samples/expected.json. Not exactly deterministic: tinyasr re-decodes the open sentence within a wall-clock
budget, so on a long recording the text varies a little with the CPU load (6 % of words seen); a text passes within
MAX_WER of the saved one.

.venv/Scripts/python.exe -X utf8 tools/check_wav.py            check
.venv/Scripts/python.exe -X utf8 tools/check_wav.py --exe target/release/tinyasr-ptt.exe   the same on the Rust program
.venv/Scripts/python.exe -X utf8 tools/check_wav.py --update   save the current texts as expected (after a deliberate
                                                               change of model, DLL or settings; say why in the README)

Each run goes through guarded-run.ps1 (compare_wav.run). A text further than MAX_WER fails with both texts.
"""
import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare_wav import ROOT, run, wer, words  # noqa: E402

EXPECTED = ROOT / "samples" / "expected.json"
MAX_WER = 0.10
CASES = [  # (sample, dictate.py options)
    ("samples/tg-crop-12-32.wav", {"gain": "off"}),
    ("samples/tg-crop-12-32-quiet26.wav", {"gain": "on"}),
    ("samples/tg-2026-12-03.wav", {"gain": "on"}),
    ("samples/tg-crop-12-32-48k.wav", {"gain": "off"}),  # microphone rate: goes through the resampler
]


def key(wav: str, opts: dict) -> str:
    return wav + "".join(f" --{k} {v}" for k, v in opts.items())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--update", action="store_true")
    p.add_argument("--exe", type=Path, help="tinyasr-ptt.exe to check instead of dictate.py")
    a = p.parse_args()
    expected = json.loads(EXPECTED.read_text(encoding="utf-8")) if EXPECTED.exists() else {}
    got, failed = {}, []
    for wav, opts in CASES:
        k = key(wav, opts)
        text, guard = run(ROOT / wav, opts, a.exe.resolve() if a.exe else None)
        got[k] = text
        if a.update:
            print(f"saved  {k}: {text}")
        elif k not in expected:
            failed.append(k)
            print(f"FAIL {k}: no expected text (run with --update)")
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
