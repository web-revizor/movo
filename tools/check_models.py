"""Checks Моделі in the real program: its own buttons pressed, a real download of Parakeet UK (671 MB, Hugging Face).
Not part of run_checks.py because of that download; run it after changing the models, their store or the page.

python -X utf8 tools/check_models.py [--app dist/movo-<version>] [--exe target/release/movo.exe]

Runs on a desktop nobody sees (desktop-tools run_hidden.ps1; without it the windows open off screen). A copy of the
portable folder --app with --exe in it, in a %TEMP% folder of its own, then: nothing is downloaded before the button;
download, cancel (nothing stays), download again, the program killed in the middle, resume; «Використовувати для
записів» saved; a sample call processed with the model, which cannot be deleted meanwhile and leaves memory after;
a damaged file: the built-in model writes the text and the record says so; download again; delete.
The buttons are found by their place in the window as it opens, 960 x 600 (settings.slint): a moved button fails the check.
Needs ~1.5 GB free. The folder and the program are removed at the end, also after a failure.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_app import SETTINGS_TITLE, memory_mb, u, until, windows_of  # noqa: E402
from run_checks import HIDDEN, ROOT  # noqa: E402

SAMPLE = ROOT / "samples" / "dialog" / "uk-mixed"
# the page, the second model, its button right under the line, and the same button with one more row above it;
# Зберегти from the window's bottom right corner (negative: counted from the right and the bottom)
PAGE, PARAKEET, BUTTON, LOWER, SAVE = (97, 392), (290, 121), (470, 322), (470, 348), (-58, -28)
fails: list[str] = []


def check(ok, what: str):
    print(("PASS " if ok else "FAIL ") + what, flush=True)
    if not ok:
        fails.append(what)


class App:
    def __init__(self, folder: Path, env: dict):
        self.p = subprocess.Popen([str(folder / "movo.exe")], env=env)
        self.tray = (until(lambda: windows_of(self.p.pid, "movo-tray"), 20) or [0])[0]
        time.sleep(1)

    def open_models(self):
        u.PostMessageW(self.tray, 0x0111, 1, 0)
        self.h = until(lambda: windows_of(self.p.pid, "Window Class", SETTINGS_TITLE), 10)[0]
        time.sleep(1.2)
        self.click(PAGE)
        self.click(PARAKEET)

    def click(self, at):
        r = wt.RECT()
        ctypes.windll.user32.GetClientRect(self.h, ctypes.byref(r))
        k = ctypes.windll.user32.GetDpiForWindow(self.h) / 96
        x, y = (r.right + at[0] * k if at[0] < 0 else at[0] * k), (r.bottom + at[1] * k if at[1] < 0 else at[1] * k)
        place = int(y) << 16 | int(x)
        for msg, keys in ((0x200, 0), (0x201, 1), (0x202, 0)):  # mouse move, left down, left up
            u.PostMessageW(self.h, msg, keys, place)
        time.sleep(0.6)

    def end(self):
        if self.p.poll() is None:
            self.p.kill()
            self.p.wait(10)


def call(records: Path, name: str) -> Path:
    """A record waiting for its pass: the program takes it up at its start."""
    d = records / name
    d.mkdir(parents=True)
    for f in ("me.wav", "them.wav"):
        shutil.copy(SAMPLE / f, d / f)
    (d / "meta.json").write_text(json.dumps({"version": 1, "started": "2026-12-06T12:05:00Z", "app": "Test", "source": "process",
                                             "duration_s": 60, "state": "processing", "audio": True, "keep_audio": True}), encoding="utf-8")
    return d


def meta(d: Path) -> dict:
    return json.loads((d / "meta.json").read_text(encoding="utf-8"))


def steps(app: Path, env: dict, records: Path, started: list):
    model = app / "models" / "parakeet-uk"

    def size() -> int:
        return sum(f.stat().st_size for f in model.glob("*")) if model.exists() else 0

    def ready() -> bool:
        f = model / "ready.json"
        return f.exists() and len(json.loads(f.read_text(encoding="utf-8")).get("files", {})) == 4

    def start() -> App:
        a = App(app, env)
        started.append(a)
        a.open_models()
        return a

    a = start()
    check(size() == 0, "nothing is downloaded before the button is pressed")
    a.click(BUTTON)
    check(until(lambda: size() > 30e6, 60), "Завантажити starts the download")
    a.click(LOWER)
    check(until(lambda: not model.exists(), 10), "Скасувати removes what came")
    time.sleep(0.5)
    a.click(BUTTON)
    check(until(lambda: size() > 100e6, 60), "the download starts again")
    a.end()
    had = size()
    a = start()
    check(size() == had > 0, f"the program killed: {had / 1e6:.0f} MB stay, nothing goes on by itself")
    a.click(LOWER)
    check(until(ready, 600), "Продовжити завантаження finishes it")
    time.sleep(1)
    a.click(BUTTON)
    a.click(SAVE)
    check(json.loads((app / "movo.json").read_text(encoding="utf-8")).get("records_model") == "parakeet-uk",
          "Використовувати для записів is saved")
    a.end()

    d = call(records, "2026-12-06_12-05-00")
    a = start()
    peak, tried, end = 0.0, False, time.monotonic() + 300
    while meta(d)["state"] == "processing" and time.monotonic() < end:
        now = memory_mb(a.p.pid)[1]
        peak = max(peak, now)
        if now > 700 and not tried:
            a.click(LOWER)
            a.click(LOWER)
            tried = True
        time.sleep(0.3)
    check(tried and ready(), "the model is not deleted while it processes a call")
    check(meta(d)["state"] == "done" and not meta(d).get("fallback"), "the call is processed with it")
    time.sleep(4)
    left = memory_mb(a.p.pid)[1]
    check(left < 300, f"its memory is given back ({peak:.0f} MB at most, {left:.0f} MB after)")
    a.end()

    with open(model / "encoder.int8.onnx", "r+b") as f:
        f.seek(300_000_000)
        b = f.read(1)
        f.seek(300_000_000)
        f.write(bytes([b[0] ^ 1]))
    d = call(records, "2026-12-06_13-05-00")
    a = start()
    until(lambda: meta(d)["state"] != "processing", 300)
    check(meta(d)["state"] == "done" and meta(d).get("fallback") == "parakeet-uk",
          "a damaged file: the built-in model writes the text, the record says so")
    check(not ready(), "and the model counts as damaged")
    a.end()
    a = start()
    a.click((470, 389))  # a damaged chosen model has two lines of text above its buttons
    check(until(ready, 600), "Завантажити ще раз repairs it")
    time.sleep(1)
    a.click(LOWER)
    a.click(LOWER)
    check(until(lambda: not model.exists(), 10), "Видалити, asked once more, deletes it")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path)
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "movo.exe")
    a = p.parse_args()
    if HIDDEN and "MOVO_CHECK_HIDDEN" not in os.environ:
        cmd = ["pwsh", "-NoProfile", "-File", str(HIDDEN), "--", sys.executable, "-X", "utf8", *sys.argv]
        sys.exit(subprocess.run(cmd, env={**os.environ, "MOVO_CHECK_HIDDEN": "1"}).returncode)
    portable = a.app or max((d for d in (ROOT / "dist").glob("movo-*") if d.is_dir()), key=lambda d: d.stat().st_mtime)
    tmp = Path(tempfile.mkdtemp(prefix="movo-models-check-"))
    started: list[App] = []
    try:
        app, records = tmp / "app", tmp / "records"
        shutil.copytree(portable, app)
        shutil.copy2(a.exe, app / "movo.exe")
        (app / "movo.json").write_text(json.dumps({"trigger": "key:135", "ui_language": "uk", "last_seen_version": "99.0.0",
                                                   "auto_update": False, "records_offer": False}), encoding="utf-8")
        env = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "MOVO_SEPARATE": "1", "MOVO_RECORDS_DIR": str(records)}
        steps(app, env, records, started)
    finally:
        for s in started:
            s.end()
        shutil.rmtree(tmp, ignore_errors=True)
        print(f"removed {tmp}" if not tmp.exists() else f"could not remove {tmp}", flush=True)
    print("all passed" if not fails else f"FAILED: {fails}")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
