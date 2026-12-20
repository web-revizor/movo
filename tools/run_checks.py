"""Runs every check of the dictation in order and prints a summary; the summary also goes to dev-docs/checks-latest.md
(date, version, each check's result, time and what was not verified; the portable build's measurements follow it).

python -X utf8 tools/run_checks.py           everything, the portable build included (~5 min after a warm build)
python -X utf8 tools/run_checks.py --fast    lint, clippy and unit tests only

None of them needs the focus or the mouse (windows open on a desktop nobody sees, desktop-tools' run_hidden.ps1, or inactive and off screen),
so the PC can be used meanwhile, also beside the daily copy. Builds and tests run through tools/build-low.ps1 (below
normal priority, 4 cargo jobs, guarded-run limits); the other checks under guarded-run.ps1, except check_wav.py, which
guards each of its runs itself.
"""
import argparse
import datetime
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
REPORT = ROOT / "dev-docs" / "checks-latest.md"
# desktop-tools (shared tools of our Windows apps): its run_hidden.ps1 keeps the checks' windows off the screen.
# Without it they run on the user's desktop, as before: the pill is then seen for a few seconds.
HIDDEN = next((f for d in (os.environ.get("DESKTOP_TOOLS_DIR"), ROOT.parent / "desktop-tools", ROOT.parent.parent / "desktop-tools")
               if d and (f := Path(d) / "desktop" / "run_hidden.ps1").is_file()), None)
SNAPSHOTS = Path(tempfile.gettempdir()) / "tinyasr-checks-settings"


def dev_model() -> str | None:
    """The model the dev settings name: the `--ignored` recognizer tests read it from MOVO_TEST_MODEL."""
    f = ROOT / "movo.json"
    return json.loads(f.read_text(encoding="utf-8")).get("model") if f.exists() else None


def guarded(mem_mb: int, sec: int, *cmd) -> list:
    return ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", str(mem_mb), "-TimeSec", str(sec), "--", *map(str, cmd)]


def hidden(mem_mb: int, sec: int, *cmd) -> list:
    """A window check on a desktop nobody sees. Not for the tray icon: it only exists on the user's own desktop."""
    return guarded(mem_mb, sec, *(["pwsh", "-NoProfile", "-File", HIDDEN, "--"] if HIDDEN else []), *cmd)


def low(*cmd) -> list:
    return ["pwsh", "-NoProfile", "-File", str(ROOT / "tools" / "build-low.ps1"), *map(str, cmd)]


def py(*args) -> list:
    return [sys.executable, "-X", "utf8", *map(str, args)]


FAST = [
    ("lint (pyflakes, tools)", guarded(1024, 120, "uvx", "pyflakes", ROOT / "tools")),
    ("clippy", low("cargo", "clippy", "--release", "--workspace", "--all-targets", "--", "-D", "warnings")),
    ("unit tests", low("cargo", "test", "--release", "--workspace", "--no-fail-fast")),
    ("recognizer tests (model and a recording)", low("cargo", "test", "--release", "-p", "movo", "--", "--ignored")),
]
FULL = [
    ("release build", low("cargo", "build", "--release", "--workspace", "--examples", "--bins")),
    ("pill window (probe)", hidden(1024, 90, ROOT / "target" / "release" / "examples" / "probe.exe")),
    ("settings window (show --check)", hidden(1024, 90, ROOT / "target" / "release" / "examples" / "show.exe",
                                              "--check", SNAPSHOTS)),
    ("settings window in English (show --check --lang en)", hidden(1024, 90, ROOT / "target" / "release" / "examples" / "show.exe",
                                                                 "--check", SNAPSHOTS, "--lang", "en")),
    ("app: tray, menu, close, first start", guarded(2048, 180, *py(ROOT / "tools" / "check_app.py"))),
    ("recognition regression", py(ROOT / "tools" / "check_wav.py")),
    ("portable build", low(*py(ROOT / "tools" / "make_portable.py"))),
    ("portable check", guarded(3072, 300, *py(ROOT / "tools" / "check_portable.py", "--report", REPORT))),
    ("a person's walk: records, player, agents, a call", hidden(6144, 600, *py(ROOT / "tools" / "check_live.py"))),
    ("installer and updates", guarded(4096, 600, *py(ROOT / "tools" / "check_release.py"))),
]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--fast", action="store_true")
    a = p.parse_args()
    version = re.search(r'^version = "([^"]+)"', (ROOT / "crates" / "app" / "Cargo.toml").read_text(encoding="utf-8"),
                        re.M).group(1)
    if m := dev_model():
        os.environ.setdefault("MOVO_TEST_MODEL", m)
    rows, failed = [], []
    for name, cmd in FAST + ([] if a.fast else FULL):
        print(f"\n=== {name}", flush=True)
        t0 = time.perf_counter()
        out = subprocess.run(list(map(str, cmd)), capture_output=True, text=True, encoding="utf-8", errors="replace",
                             cwd=ROOT)
        took = time.perf_counter() - t0
        text = out.stdout + out.stderr
        print(text.rstrip()[-4000:], flush=True)
        not_verified = sorted({ln[5:].strip() for ln in text.splitlines() if ln.startswith("SKIP ")})
        ok = out.returncode == 0
        if not ok:
            failed.append(name)
        rows.append(f"| {name} | {'pass' if ok else '**FAIL**'} | {took:.0f} s | {'; '.join(not_verified) or '—'} |")
    when = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    table = "\n".join(["| check | result | time | not verified |", "|---|---|---|---|", *rows])
    old = REPORT.read_text(encoding="utf-8") if REPORT.exists() else ""
    portable = re.search(r"\n## Portable build\n.*?(?=\n## |\Z)", old, re.S)
    REPORT.parent.mkdir(exist_ok=True)
    REPORT.write_text(f"# Checks of the Movo\n\n{when}, version {version}"
                      f"{', --fast' if a.fast else ''} (tools/run_checks.py)\n\n{table}\n"
                      + (portable.group(0) if portable else ""), encoding="utf-8", newline="\n")
    print(f"\n{table}\n\n{'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}  → {REPORT}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
