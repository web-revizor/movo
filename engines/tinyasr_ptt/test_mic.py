"""Checks of mic.Mic with a fake stream: when the microphone is open in each mode, and switching the mode.

python test_mic.py
"""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from mic import Mic  # noqa: E402

failed = []
log = []


class Fake:
    def __init__(self):
        log.append("open")

    def stop(self):
        log.append("stop")

    def close(self):
        log.append("close")


def check(name, got, want):
    ok = got == want
    print(f"{'PASS' if ok else 'FAIL'} {name}: {got}")
    if not ok:
        failed.append(name)


m = Mic(Fake, only_recording=False)
m.sync(recording=False)
check("always: open while idle", m.is_open, True)
m.sync(recording=True)
m.sync(recording=False)
check("always: one stream across a recording", log, ["open"])

m.only_recording = True
m.sync(recording=False)
check("switch to only-recording while idle: closed", (m.is_open, log[1:]), (False, ["stop", "close"]))
log.clear()
m.sync(recording=True)
check("only-recording: opens for the recording", (m.is_open, log), (True, ["open"]))
m.only_recording = False
m.sync(recording=True)
check("switch back during a recording: stays open", (m.is_open, log), (True, ["open"]))
m.only_recording = True
m.sync(recording=False)
check("only-recording: closed after the recording", (m.is_open, log), (False, ["open", "stop", "close"]))
m.close()
check("close() when already closed: nothing", log, ["open", "stop", "close"])
print("all passed" if not failed else f"FAILED: {failed}")
sys.exit(1 if failed else 0)
