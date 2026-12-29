"""Runs every check of the dictation in order and prints a summary; the summary also goes to dev-docs/checks-latest.md
(date, version, each check's result, time and what was not verified; the portable build's measurements follow it).

python -X utf8 tools/run_checks.py           everything, the portable build included (~5 min after a warm build)
python -X utf8 tools/run_checks.py --fast    lint, clippy and unit tests only
  --models <store folder>   the walk makes summaries too, with the qwen3.5-4b kept there (the video card, some minutes)
  --old <portable folder>   the installer check begins with this released version and updates it, e.g. dist/movo-1.5.0
  --no-calls                the walk leaves out the calls: a Movo in use on this PC offers them on the screen as well

The portable build goes to dist/check/, so a released folder in dist/ stays as it is.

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
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
REPORT = ROOT / "dev-docs" / "checks-latest.md"
# desktop-tools (shared tools of our Windows apps): its run_hidden.ps1 keeps the checks' windows off the screen.
# Without it they run on the user's desktop, as before: the pill is then seen for a few seconds.
HIDDEN = next((f for d in (os.environ.get("DESKTOP_TOOLS_DIR"), ROOT.parent / "desktop-tools", ROOT.parent.parent / "desktop-tools")
               if d and (f := Path(d) / "desktop" / "run_hidden.ps1").is_file()), None)
CHECKED = ROOT / "dist" / "check"
VERSION = re.search(r'^version = "([^"]+)"', (ROOT / "crates" / "app" / "Cargo.toml").read_text(encoding="utf-8"), re.M).group(1)
APP = CHECKED / f"movo-{VERSION}"
SNAPSHOTS = Path(tempfile.gettempdir()) / "tinyasr-checks-settings"
BRAND_SNAPSHOTS = SNAPSHOTS.with_name("tinyasr-checks-settings-brand")
# windows with sample values, each on a desktop of its own and with nothing shared: these run at the same time
TOGETHER = "settings window"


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


# needs a downloaded model and cases made by the Python libraries (dev-docs/plans/2026-12-23-emoji.md)
EMOJI = "the_model_answers_in_time"

# need a player of their own: check_music.py runs them
MUSIC = ["--skip", "a_real_program_fades", "--skip", "a_real_player_is_paused"]

FAST = [
    ("lint (pyflakes, tools)", guarded(1024, 120, "uvx", "pyflakes", ROOT / "tools")),
    ("UI Kit parts as brought (kit_slint --check)", py(ROOT / "tools" / "kit_slint.py", "--check")),
    ("clippy", low("cargo", "clippy", "--release", "--workspace", "--all-targets", "--", "-D", "warnings")),
    ("unit tests", low("cargo", "test", "--release", "--workspace", "--no-fail-fast")),
    ("recognizer tests (model and a recording)", low("cargo", "test", "--release", "-p", "movo", "--", "--ignored", *MUSIC,
                                                     *([] if "MOOD_MODEL" in os.environ else ["--skip", EMOJI]))),
]
FULL = [
    ("release build", low("cargo", "build", "--release", "--workspace", "--examples", "--bins")),
    ("pill window (probe)", hidden(1024, 90, ROOT / "target" / "release" / "examples" / "probe.exe")),
    ("settings window (show --check)", hidden(1024, 150, ROOT / "target" / "release" / "examples" / "show.exe",
                                              "--check", SNAPSHOTS)),
    ("settings window in English (show --check --lang en)", hidden(1024, 150, ROOT / "target" / "release" / "examples" / "show.exe",
                                                                 "--check", SNAPSHOTS, "--lang", "en")),
    ("settings window, brand look (show --check --look brand)", hidden(1024, 150, ROOT / "target" / "release" / "examples" / "show.exe",
                                                                       "--check", BRAND_SNAPSHOTS, "--look", "brand")),
    *((f"settings window by real keys, half {n} (show --keys {n})", hidden(1024, 300, ROOT / "target" / "release" / "examples" / "show.exe",
                                                                           "--keys", n)) for n in "12"),
    *((f"every page begins at one height and fits, {' '.join(look)} (show --pages)", hidden(1500, 150, ROOT / "target" / "release" / "examples" / "show.exe",
                                                                                           "--pages", "-", *look))
      for look in (("--look", "brand"), ("--look", "brand", "--lang", "en"), ("--theme", "light"), ("--theme", "light", "--lang", "en"))),
    ("nothing moves while a page comes (show --moves)", hidden(1500, 900, ROOT / "target" / "release" / "examples" / "show.exe",
                                                              "--moves", "-", "--look", "brand")),
    ("app: tray, menu, close, first start", guarded(2048, 180, *py(ROOT / "tools" / "check_app.py"))),
    ("music during dictation", low(*py(ROOT / "tools" / "check_music.py"))),
    ("recognition regression", py(ROOT / "tools" / "check_wav.py")),
    ("portable build", low(*py(ROOT / "tools" / "make_portable.py", "--out", CHECKED))),
    ("portable check", guarded(3072, 300, *py(ROOT / "tools" / "check_portable.py", "--zip", CHECKED / f"movo-{VERSION}.zip", "--report", REPORT))),
    ("a person's walk: records, player, agents, a call", hidden(8192, 1500, *py(ROOT / "tools" / "check_live.py", "--app", APP))),
    ("installer and updates", guarded(4096, 900, *py(ROOT / "tools" / "check_release.py", "--app", APP))),
]


def run(cmd):
    t0 = time.perf_counter()
    out = subprocess.run(list(map(str, cmd)), capture_output=True, text=True, encoding="utf-8", errors="replace", cwd=ROOT)
    return out, time.perf_counter() - t0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--fast", action="store_true")
    p.add_argument("--models", type=Path)
    p.add_argument("--old", type=Path)
    p.add_argument("--no-calls", action="store_true")
    a = p.parse_args()
    walk = next(cmd for name, cmd in FULL if name.startswith("a person's walk"))
    walk += ["--models", str(a.models)] if a.models else []
    walk += ["--skip", "calls"] if a.no_calls else []
    FULL[-1][1].extend(["--old", str(a.old)] if a.old else [])
    if m := dev_model():
        os.environ.setdefault("MOVO_TEST_MODEL", m)
    rows, failed = [], []
    checks = FAST + ([] if a.fast else FULL)
    pool = ThreadPoolExecutor()
    begun = {}
    for name, cmd in checks:
        print(f"\n=== {name}", flush=True)
        if name.startswith(TOGETHER) and name not in begun:
            begun = {n: pool.submit(run, c) for n, c in checks if n.startswith(TOGETHER)}
        out, took = begun[name].result() if name in begun else run(cmd)
        text = out.stdout + out.stderr
        if EMOJI in cmd:
            text += "\nSKIP the emoji model against its cases: no MOOD_MODEL"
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
    REPORT.write_text(f"# Checks of the Movo\n\n{when}, version {VERSION}"
                      f"{', --fast' if a.fast else ''} (tools/run_checks.py)\n\n{table}\n"
                      + (portable.group(0) if portable else ""), encoding="utf-8", newline="\n")
    print(f"\n{table}\n\n{'all passed' if not failed else 'FAILED: ' + ', '.join(failed)}  → {REPORT}")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
