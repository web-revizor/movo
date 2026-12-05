"""Push-to-talk dictation with tinyasr (Telegram's on-device model).

Hold the trigger (a mouse button or key, learned once with --learn), speak, release: the text is pasted into the
focused window. A short click (under click_seconds; mouse macros send press and release at once) starts a recording
that the next click stops. Recognition runs live while you speak (tinyasr Session: streaming pass plus re-decodes of the open
sentence), so the text is ready right after release.

  python dictate.py --learn        press the button to use; saved to tinyasr-ptt.json
  python dictate.py                run (Ctrl+C or close the window to quit)
  python dictate.py --wav f.wav    offline check: feed a WAV, print the text, paste nothing
                                   (--realtime: at speaking pace, to measure the wait after release)

The trigger may be a combination (modifiers + a mouse button or key, or modifiers only): see trigger.py.

Settings: tinyasr-ptt.json in the repository root (created with defaults on first run); relative "dll" and
"model" paths count from that folder.
"""
import argparse
import ctypes
import json
import queue
import subprocess
import sys
import threading
import time
import traceback
import wave
from collections import deque
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))

import asr  # noqa: E402
import trigger  # noqa: E402
from gain import AutoGain  # noqa: E402
from mic import Mic  # noqa: E402

CONFIG = ROOT / "tinyasr-ptt.json"
DEFAULTS = {
    "trigger": "",
    "dll": "engines/tinyasr-dll/target/release/tinyasr.dll",
    "model": "F:/Models/stt/tinyasr/en-ru-uk.tzf",
    "lang": "uk",
    "beam": 4,
    "threads": 4,
    "input_device": None,
    "min_seconds": 0.3,
    "click_seconds": 0.3,
    "trailing_space": True,
    "beep": False,
    "overlay": True,
    "overlay_position": "bottom-center",
    "auto_gain": True,  # the earshot VAD misses quiet speech without it
    "overlay_theme": "auto",
    "tray": False,
    "mic_only_recording": False,
}
VERSION = "1.1.0"
ICONS = HERE / "icons"
MUTEX = r"Local\tinyasr-ptt"
SR = 16000
PREROLL_S = 0.5


def load_config() -> dict:
    cfg = dict(DEFAULTS)
    if CONFIG.exists():
        user = json.loads(CONFIG.read_text(encoding="utf-8"))
        if unknown := sorted(set(user) - set(DEFAULTS)):
            sys.exit(f"{CONFIG.name}: unknown settings {unknown}; known: {sorted(DEFAULTS)}")
        cfg.update(user)
    return cfg


def place(path: str) -> Path:
    """A path from the settings; a relative one counts from the folder that holds tinyasr-ptt.json."""
    p = Path(path)
    return p if p.is_absolute() else ROOT / p


def save_config(cfg: dict):
    CONFIG.write_text(json.dumps(cfg, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
    json.loads(CONFIG.read_text(encoding="utf-8"))


def single_instance():
    """Holds a named mutex for the process's life; exits if another dictation (or --learn) already holds it."""
    k = ctypes.windll.kernel32
    k.CreateMutexW.restype = ctypes.c_void_p
    single_instance.handle = k.CreateMutexW(None, False, MUTEX)
    if k.GetLastError() == 183:  # ERROR_ALREADY_EXISTS
        sys.exit("Диктування вже запущене (значок у треї). Спершу закрий його: правий клік → Вийти.")


def learn_button() -> str:
    """Runs --learn in a console window of its own and waits for it; returns the trigger then saved (the old one if
    the window was closed without saving)."""
    py = Path(sys.executable).with_name("python.exe")  # pythonw has no console to show the presses in
    subprocess.run([str(py), "-I", "-X", "utf8", str(HERE / "dictate.py"), "--learn", "--child"],
                   creationflags=subprocess.CREATE_NEW_CONSOLE)
    return load_config()["trigger"]


def windowless_errors():
    """Without a console (pythonw) errors and exit messages show in a message box."""
    def box(text: str):
        ctypes.windll.user32.MessageBoxW(None, text, "tinyasr dictation", 0x10)

    def hook(kind, value, tb):
        box("".join(traceback.format_exception(kind, value, tb))[-1500:])

    sys.excepthook = hook
    threading.excepthook = lambda a: hook(a.exc_type, a.exc_value, a.exc_traceback)
    return box


def beep(freq: int, on: bool):
    if on:
        import winsound
        threading.Thread(target=winsound.Beep, args=(freq, 60), daemon=True).start()


def paste(text: str):
    import pyperclip
    import keys
    old = pyperclip.paste()
    pyperclip.copy(text)
    time.sleep(0.03)
    keys.send_paste()
    time.sleep(0.25)  # let the target read the clipboard before it is restored
    pyperclip.copy(old)


class Dictation:
    """One recording at a time: start() opens a session fed from a worker thread, feed() queues audio at the
    recording rate, stop() returns the text once the worker has finished."""

    def __init__(self, models: asr.Models, cfg: dict, on_text=None):
        self.models, self.cfg = models, cfg
        self.on_text = on_text  # on_text(sure, draft) from the worker when the text heard so far changes
        self.q: queue.Queue = queue.Queue()
        self.result: queue.Queue = queue.Queue()
        self.busy = False
        self.samples = 0
        self.agc = AutoGain() if cfg["auto_gain"] else None  # kept across recordings: it learns the microphone

    def start(self, rate: int, preroll: list):
        self.busy, self.samples = True, 0
        self.q = queue.Queue()
        self.result = queue.Queue()
        for c in preroll:
            self.q.put(c)
        threading.Thread(target=self._work, args=(rate, self.q, self.result), daemon=True).start()

    def feed(self, chunk: np.ndarray):
        self.samples += len(chunk)
        self.q.put(chunk)

    def stop(self) -> str:
        self.q.put(None)
        text = self.result.get()
        self.busy = False
        return text

    def _work(self, rate: int, q: queue.Queue, result: queue.Queue):
        text = ""
        s = None
        try:
            import soxr
            # mic rate -> 16 kHz -> gain -> recognizer
            rs = soxr.ResampleStream(rate, SR, 1, dtype="float32") if rate != SR else None
            s = self.models.session(self.cfg["lang"], int(self.cfg["beam"]))

            def push(x: np.ndarray, last: bool = False):
                y = rs.resample_chunk(x, last=last) if rs else x
                if len(y):
                    s.push(self.agc.process(y) if self.agc else y)

            shown = ("", "")
            while (c := q.get()) is not None:
                push(np.asarray(c, dtype=np.float32).reshape(-1))
                if self.on_text and (now := s.parts()) != shown:
                    shown = now
                    self.on_text(*now)
            push(np.zeros(0, np.float32), last=True)
            text = s.finish()
        finally:
            if s:
                s.close()
            result.put(text)


def run_wav(models: asr.Models, cfg: dict, path: str, realtime: bool):
    with wave.open(path, "rb") as w:
        rate, ch, width = w.getframerate(), w.getnchannels(), w.getsampwidth()
        raw = w.readframes(w.getnframes())
    if width != 2:
        sys.exit("--wav: 16-bit PCM only")
    x = np.frombuffer(raw, np.int16).astype(np.float32).reshape(-1, ch).mean(axis=1) / 32768.0
    d = Dictation(models, cfg)
    d.start(rate, [])
    t0 = time.perf_counter()
    step = rate // 50  # 20 ms blocks, as from the microphone
    for i in range(0, len(x), step):
        d.feed(x[i:i + step])
        if realtime:
            time.sleep(max(0.0, t0 + (i + step) / rate - time.perf_counter()))
    fed = time.perf_counter() - t0
    t1 = time.perf_counter()
    text = d.stop()
    print(f"audio={len(x) / rate:.1f}s  fed in {fed:.2f}s  finish+wait={time.perf_counter() - t1:.2f}s")
    print(text)


def step(st: str, t0: float, kind: str, ts: float, click: float) -> tuple:
    """Trigger state machine: (state, start time, action) after a "press" / "release" at time ts.
    Held longer than `click` s: push-to-talk, release stops. A shorter click (mouse macros press and release at
    once) latches: recording goes on until the next press. "stop" (the pill's stop button) ends a recording in either
    state. action: "begin", "end" (t0 still the start) or None."""
    if kind == "stop" and st in ("holding", "latched"):
        return "idle", t0, "end"
    if kind == "press" and st == "idle":
        return "holding", ts, "begin"
    if kind == "press" and st == "latched":
        return "idle", t0, "end"
    if kind == "release" and st == "holding":
        return ("latched", t0, None) if ts - t0 < click else ("idle", t0, "end")
    return st, t0, None


def run_live(models: asr.Models, cfg: dict):
    import sounddevice as sd

    dev = cfg["input_device"]
    rate = int(sd.query_devices(dev, kind="input")["default_samplerate"])
    pre = deque(maxlen=max(1, int(PREROLL_S * rate / (rate // 50))))
    level = {"v": 0.0}
    pill = None
    if cfg["overlay"]:
        from overlay import Pill
        pill = Pill(level_provider=lambda: level["v"], position=cfg["overlay_position"], theme=cfg["overlay_theme"],
                    on_stop=lambda: events.put(("stop", time.monotonic())))
        pill.start()
    d = Dictation(models, cfg, on_text=pill.set_text if pill else None)
    quit_ = threading.Event()
    hooks = {"t": None}
    relearning = threading.Lock()

    def tip() -> str:
        return f"Диктування: утримуй {trigger.describe(cfg['trigger'])}"

    def listen():
        hooks["t"] = trigger.Trigger(cfg["trigger"], lambda: events.put(("press", time.monotonic())),
                                     lambda: events.put(("release", time.monotonic())))
        if not hooks["t"].start():
            raise RuntimeError("could not install input hooks")

    def change_button():
        if not relearning.acquire(blocking=False):  # the learn window is already open
            return
        try:
            hooks["t"].stop()
            cfg["trigger"] = learn_button()
            listen()
            tray.set_state(ICONS / "idle.ico", tip())
        finally:
            relearning.release()

    def toggle(name: str):
        cfg[name] = not cfg[name]
        saved = load_config()  # only this setting changes in the file
        saved[name] = cfg[name]
        save_config(saved)

    def toggle_mic():
        toggle("mic_only_recording")
        mic.only_recording = cfg["mic_only_recording"]
        mic.sync(recording=rec["on"])
        if not mic.is_open:
            pre.clear()  # audio from before the switch must not start the next recording

    def toggle_autostart():
        (autostart.disable if autostart.enabled() else autostart.enable)()

    tray = None
    if cfg["tray"]:
        import autostart
        from tray import Tray
        autostart.refresh()
        tray = Tray(tip(), ICONS / "idle.ico", [
            ("Змінити кнопку…", lambda: threading.Thread(target=change_button, daemon=True, name="relearn").start()),
            ("Звук запису", lambda: toggle("beep"), lambda: cfg["beep"]),
            ("Мікрофон лише під час запису", toggle_mic, lambda: cfg["mic_only_recording"]),
            ("Запускати з Windows", toggle_autostart, autostart.enabled),
            ("Вийти", quit_.set)])
        tray.start()
    lock = threading.Lock()
    rec = {"on": False}
    events: queue.Queue = queue.Queue()

    def open_stream():
        s = sd.InputStream(device=dev, samplerate=rate, channels=1, dtype="float32", blocksize=rate // 50,
                           callback=on_audio)
        s.start()
        return s

    mic = Mic(open_stream, cfg["mic_only_recording"])

    def on_audio(data, frames, _t, status):
        c = data[:, 0].copy()
        with lock:
            if rec["on"]:
                d.feed(c)
                level["v"] = float(np.sqrt(np.mean(c * c))) if len(c) else 0.0
            else:
                pre.append(c)

    def begin():
        with lock:
            d.start(rate, list(pre))
            pre.clear()
            rec["on"] = True
        mic.sync(recording=True)
        beep(880, cfg["beep"])
        if tray:
            tray.set_state(ICONS / "recording.ico", "Диктування: запис")
        if pill:
            pill.show_recording()

    def end(spoken: float):
        with lock:
            rec["on"] = False
            level["v"] = 0.0
        mic.sync(recording=False)
        beep(660, cfg["beep"])
        if tray:
            tray.set_state(ICONS / "idle.ico", tip())
        if pill:
            pill.show_processing()
        t1 = time.perf_counter()
        text = d.stop().strip()
        wait = time.perf_counter() - t1
        if spoken < cfg["min_seconds"] or not text:
            print(f"   (nothing: {spoken:.1f}s)", flush=True)
            if pill:
                pill.flash_failure("Нічого не почуто")
            return
        print(f"   {spoken:.1f}s → {wait:.2f}s after stop: {text}", flush=True)
        paste(text + (" " if cfg["trailing_space"] else ""))
        if pill:
            pill.flash_success()

    def control():
        # one thread handles the trigger's events in order
        st, t0 = "idle", 0.0
        while True:
            kind, ts = events.get()
            st, t0, action = step(st, t0, kind, ts, cfg["click_seconds"])
            if action == "begin":
                begin()
                print("● recording... (release to stop, or click again if you clicked)", flush=True)
            elif action == "end":
                end(ts - t0)

    threading.Thread(target=control, daemon=True, name="ptt-control").start()
    mic.sync(recording=False)
    try:
        listen()
        print(f"Ready. Hold {trigger.describe(cfg['trigger'])} and speak; Ctrl+C to quit.", flush=True)
        while not quit_.wait(0.5):
            pass
    except KeyboardInterrupt:
        pass
    finally:
        if hooks["t"]:
            hooks["t"].stop()
        mic.close()
        if tray:
            tray.stop()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--learn", action="store_true", help="press the button / key to use, save it")
    p.add_argument("--wav", help="offline check on a 16-bit WAV")
    p.add_argument("--realtime", action="store_true", help="with --wav: feed at speaking pace (measures the wait after release)")
    p.add_argument("--gain", choices=["on", "off"], help="with --wav: auto gain on / off whatever the settings say")
    p.add_argument("--dll", help="with --wav: this tinyasr.dll instead of the one in the settings")
    p.add_argument("--child", action="store_true", help=argparse.SUPPRESS)  # --learn started by learn_button()
    a = p.parse_args()
    if sys.stderr is None:
        box = windowless_errors()
        try:
            run(a)
        except SystemExit as e:
            if e.code not in (None, 0):
                box(str(e.code))
            raise
        return
    run(a)


def run(a):
    cfg = load_config()
    if not CONFIG.exists():
        save_config(cfg)
    if a.gain:
        cfg["auto_gain"] = a.gain == "on"
    if a.dll:
        cfg["dll"] = a.dll

    if not a.wav and not a.child:
        single_instance()
    if a.learn:
        print("Press and release the button, key or combination you want to hold for dictation.\n"
              "Every press shows below. Press the same one twice in a row to save it. Ctrl+C or close to quit.\n"
              "If your button shows nothing, Windows does not see it: set it to a key (e.g. F13) in the mouse's own software.\n",
              flush=True)
        try:
            t = trigger.learn(show=lambda s: print(s, flush=True))
        except KeyboardInterrupt:
            sys.exit("Cancelled, nothing saved.")
        cfg["trigger"] = t
        save_config(cfg)
        if a.child:
            print(f"\n✓ Збережено: {trigger.describe(t)}. Вікно закриється саме.")
            time.sleep(1.5)
        else:
            print(f"\n✓ Saved: {trigger.describe(t)}  ({t})  →  {CONFIG.name}\nNow run start-tinyasr.cmd.")
        return

    t0 = time.perf_counter()
    models = asr.Models(place(cfg["dll"]), place(cfg["model"]), int(cfg["threads"]))
    print(f"tinyasr loaded in {time.perf_counter() - t0:.2f}s ({Path(cfg['model']).name}, lang {cfg['lang']})")
    if a.wav:
        run_wav(models, cfg, a.wav, a.realtime)
        return
    if not cfg["trigger"] and cfg["tray"]:
        cfg["trigger"] = learn_button()
    if not cfg["trigger"]:
        sys.exit("Кнопку не вибрано: запусти learn-button.cmd.")
    run_live(models, cfg)


if __name__ == "__main__":
    main()
