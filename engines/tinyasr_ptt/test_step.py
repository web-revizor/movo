"""Checks dictate.step (hold vs click-to-latch). Run: .venv/Scripts/python.exe -X utf8 engines/tinyasr_ptt/test_step.py"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from dictate import step  # noqa: E402

fails = 0


def run(events, click=0.3):
    st, t0, acts = "idle", 0.0, []
    for kind, ts in events:
        st, t0, a = step(st, t0, kind, ts, click)
        if a:
            acts.append((a, round(ts - t0, 2)))
    return st, acts


def check(name, got, want):
    global fails
    fails += got != want
    print(f"{'PASS' if got == want else 'FAIL'} {name}: {got}" + ("" if got == want else f" (want {want})"))


check("hold 2 s: begin, end at release", run([("press", 10), ("release", 12)]), ("idle", [("begin", 0), ("end", 2)]))
check("macro click, click 5 s later: latched then end",
      run([("press", 10), ("release", 10.01), ("press", 15), ("release", 15.01)]),
      ("idle", [("begin", 0), ("end", 5)]))
check("one click only: still recording", run([("press", 10), ("release", 10.05)]), ("latched", [("begin", 0)]))
check("repeat press while holding ignored", run([("press", 10), ("press", 10.5), ("release", 11)]),
      ("idle", [("begin", 0), ("end", 1)]))
check("stray release when idle ignored", run([("release", 3)]), ("idle", []))
check("stop button while latched: end", run([("press", 10), ("release", 10.01), ("stop", 14)]), ("idle", [("begin", 0), ("end", 4)]))
check("stop button while held: end, later release ignored",
      run([("press", 10), ("stop", 12), ("release", 13)]), ("idle", [("begin", 0), ("end", 2)]))
check("stop button when idle ignored", run([("stop", 3)]), ("idle", []))
print("all passed" if not fails else f"{fails} failed")
sys.exit(1 if fails else 0)
