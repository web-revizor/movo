"""Runs every check of the tinyasr dictation in order and prints a summary; the summary also goes to
dev-docs/checks-latest.md (date, version, each check's result, time and what was not verified).

.venv/Scripts/python.exe -X utf8 tools/run_checks.py            everything, the portable build included (~2 min)
.venv/Scripts/python.exe -X utf8 tools/run_checks.py --fast     lint and unit checks only (seconds)

None of them needs the focus or the mouse (the overlay check runs with --quiet), so the PC can be used meanwhile;
the pill shows for ~12 s. Each check runs under ~/.claude/tools/sandbox-run/guarded-run.ps1 except check_wav.py, which
guards each of its runs itself. The portable check needs no other dictation running; else its tray part is reported as
not verified.
"""
import argparse
import datetime
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PY = ROOT / ".venv" / "Scripts" / "python.exe"
APP = ROOT / "engines" / "tinyasr_ptt"
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
REPORT = ROOT / "dev-docs" / "checks-latest.md"


def guarded(mem_mb: int, sec: int, *cmd) -> list:
    return ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", str(mem_mb), "-TimeSec", str(sec), "--", *map(str, cmd)]


def py(*args) -> list:
    return [PY, "-X", "utf8", *args]


FAST = [
    ("lint (pyflakes)", guarded(1024, 120, "uvx", "pyflakes", APP, ROOT / "tools")),
    ("trigger state machine", guarded(512, 30, *py(APP / "test_step.py"))),
    ("trigger parsing / learning", guarded(512, 30, *py(APP / "test_trigger.py"))),
    ("paste keys", guarded(512, 30, *py(APP / "test_keys.py"))),
    ("tray icon", guarded(512, 30, *py(APP / "test_tray.py"))),
    ("microphone open / closed", guarded(512, 30, *py(APP / "test_mic.py"))),
    ("start with Windows (test key)", guarded(512, 30, *py(APP / "test_autostart.py"))),
]
FULL = [
    ("recording pill (--quiet)", guarded(2048, 90, *py(APP / "test_overlay.py", "--quiet"))),
    ("recognition regression", py(ROOT / "tools" / "check_wav.py")),
    ("portable build", guarded(3072, 900, *py(ROOT / "tools" / "make_portable.py"))),
    ("portable check", guarded(3072, 300, *py(ROOT / "tools" / "check_portable.py"))),
]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--fast", action="store_true")
    a = p.parse_args()
    version = re.search(r'^VERSION = "([^"]+)"', (APP / "dictate.py").read_text(encoding="utf-8"), re.M).group(1)
    rows, failed = [], []
    for name, cmd in FAST + ([] if a.fast else FULL):
        print(f"\n=== {name}", flush=True)
        t0 = time.perf_counter()
        out = subprocess.run(list(map(str, cmd)), capture_output=True, text=True, encoding="utf-8", errors="replace",
                             cwd=ROOT)
        took = time.perf_counter() - t0
        text = out.stdout + out.stderr
        print(text.rstrip(), flush=True)
        not_verified = sorted({l[5:].strip() for l in text.splitlines() if l.startswith("SKIP ")})
        ok = out.returncode == 0
        if not ok:
            failed.append(name)
        rows.append(f"| {name} | {'pass' if ok else '**FAIL**'} | {took:.0f} s | {'; '.join(not_verified) or '—'} |")
    when = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    table = "\n".join(["| check | result | time | not verified |", "|---|---|---|---|", *rows])
    REPORT.parent.mkdir(exist_ok=True)
    REPORT.write_text(f"# Checks of the tinyasr dictation\n\n{when}, version {version}"
                      f"{', --fast' if a.fast else ''} (tools/run_checks.py)\n\n{table}\n", encoding="utf-8", newline="\n")
    print(f"\n{table}\n\n{'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}  → {REPORT}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
