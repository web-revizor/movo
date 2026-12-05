"""Checks trigger parsing, matching and learning on simulated events (no hooks installed).

Run: .venv/Scripts/python.exe -X utf8 engines/tinyasr_ptt/test_trigger.py
"""
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trigger as T  # noqa: E402

fails = 0


def check(name, got, want):
    global fails
    ok = got == want
    fails += not ok
    print(f"{'PASS' if ok else 'FAIL'} {name}: {got!r}" + ("" if ok else f" (want {want!r})"))


def sim(trig: str, events):
    """Feed (part, pressed) events through Trigger._handle with modifier tracking; returns (calls, swallowed flags)."""
    calls = []
    t = T.Trigger(trig, lambda: calls.append("press"), lambda: calls.append("release"))
    mods = set()
    sw = []
    for part, pressed in events:
        before = frozenset(mods)
        if part in T.MOD_ORDER:
            (mods.add if pressed else mods.discard)(part)
        sw.append(t._handle(part, pressed, before))
    time.sleep(0.05)  # callbacks run on threads
    return calls, sw


def learn_sim(events, confirm=1):
    """Run learn()'s handler logic on events by patching _Hooks to replay them."""
    orig = T._Hooks

    class Fake:
        def __init__(self, handler, monitor=None):
            self.handler = handler

        def start(self):
            for part, pressed in events:
                self.handler(part, pressed, frozenset())
            return True

        def stop(self):
            pass

    T._Hooks = Fake
    try:
        return T.learn(timeout=0.3, confirm=confirm)
    finally:
        T._Hooks = orig


check("parse ctrl+mouse:x1", T.parse("ctrl+mouse:x1"), (frozenset({"ctrl"}), "mouse:x1"))
check("describe ctrl+alt+key:68", T.describe("ctrl+alt+key:68"), "Ctrl + Alt + D")
check("describe key:124", T.describe("key:124"), "F13")

check("x2 alone fires, swallowed", sim("mouse:x2", [("mouse:x2", True), ("mouse:x2", False)]),
      (["press", "release"], [True, True]))
check("x2 with ctrl held: no fire for plain x2", sim("mouse:x2", [("ctrl", True), ("mouse:x2", True), ("mouse:x2", False)])[0], [])
check("ctrl+x1 fires", sim("ctrl+mouse:x1", [("ctrl", True), ("mouse:x1", True), ("mouse:x1", False), ("ctrl", False)]),
      (["press", "release"], [False, True, True, False]))
check("ctrl+x1 without ctrl: no fire", sim("ctrl+mouse:x1", [("mouse:x1", True), ("mouse:x1", False)])[0], [])
check("key repeat counts once", sim("key:124", [("key:124", True), ("key:124", True), ("key:124", False)])[0],
      ["press", "release"])
check("ctrl+win (modifiers only) fires, not swallowed",
      sim("ctrl+win", [("ctrl", True), ("win", True), ("win", False), ("ctrl", False)]),
      (["press", "release"], [False, False, False, False]))

check("learn x2", learn_sim([("mouse:x2", True), ("mouse:x2", False)]), "mouse:x2")
check("learn ctrl+alt+D", learn_sim([("ctrl", True), ("alt", True), ("key:68", True), ("key:68", False),
                                     ("alt", False), ("ctrl", False)]), "ctrl+alt+key:68")
check("learn ctrl+win", learn_sim([("ctrl", True), ("win", True), ("win", False), ("ctrl", False)]), "ctrl+win")
check("learn refuses plain A, then takes F13", learn_sim([("key:65", True), ("key:65", False),
                                                         ("key:124", True), ("key:124", False)]), "key:124")

X2 = [("mouse:x2", True), ("mouse:x2", False)]
F13 = [("key:124", True), ("key:124", False)]
check("confirm=2: one press is not enough", learn_sim(X2, confirm=2), None)
check("confirm=2: x2, F13, F13 -> F13", learn_sim(X2 + F13 + F13, confirm=2), "key:124")
check("confirm=2: x2, F13, x2 -> nothing", learn_sim(X2 + F13 + X2, confirm=2), None)

print(f"\n{'all passed' if not fails else f'{fails} failed'}")
sys.exit(1 if fails else 0)
