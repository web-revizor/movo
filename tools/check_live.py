"""Walks through the built program as a person does: the window's buttons pressed, names typed, the player heard, an
agent's commands given, calls noticed and recorded. What each step must do is read from the files and the sound.

python -X utf8 tools/check_live.py [--app dist/movo-<version>] [--only records|broken|calls|summary|model|auto|data|stop|download|emoji]
  [--shots <folder>] [--models <store folder>] [--aloud]

Start it on a desktop nobody sees (desktop-tools' run_hidden.ps1; run_checks.py does): the window is driven by posted
messages at fixed places of its 960 × 600 layout, so a changed layout fails here and the places below are corrected.
Needs the portable folder (tools/make_portable.py), the examples `hear` and `fake_call`
(cargo build --release -p audio --examples) and samples/dialog/uk-d2 (private; SKIP without it).

records: a call of three known voices with a silent microphone is processed; processed again with replacements, the
  comparison shows up, one change is refused and the rest saved; a speaker becomes a person, the person gets a
  category, the filters and the search follow; agents see nothing, then the opened category, name the record, and see
  nothing once access is off; the player's sound is caught from Windows and found in the recording: from a line, after
  a jump of 10 s, at 1.5×, silent after the pause; a broken replacements.json is kept (--only broken).
calls: `fake_call` takes the microphone and plays: alone on the microphone it is no call; with sound it is offered,
  recorded by the prompt's button and stopped after it ends; a recording started by hand before the sound stops with
  the call too. The real microphone is open meanwhile: what it heard is never printed and goes with the folder. A
  Movo running on this PC offers these calls as well. SKIP when another program is in a call.

summary: a stand-in server on 127.0.0.1 is connected in the settings; nothing goes to it before «Надіслати» in the question,
  names are hidden, «Скасувати» ends the request, asked again there is no question and the summary is kept beside the record
  with its points at lines of the text and the server that made it; disconnected in Моделі, found there again by Movo and
  connected; a server that is gone is told on the page; another program at its port ends the consent and gets no text.
model (the same, and auto and download, only while the program shows the models for summaries: BUILT_IN below; with --models,
  a store holding the downloaded model qwen3.5-4b; the video card is used for about a minute): the summary of an invented talk is asked on its page, stopped, asked again and kept beside the record with its points
  at lines of the text; the program killed leaves no model running; the real model file is only linked.

data: records, models and dictations moved from Система to a folder chosen in the system's dialog, Movo restarted by itself,
  the old folders gone, every file the same byte for byte, movo-cli reads the moved records; then moved to another folder.
stop: a move given up midway by «Скасувати»: the new folder is empty, the old one whole; a move asked for during a recording
  waits, and goes by itself once the recording is over and written down. The real microphone is open for some seconds.
auto (only with --models): two recordings without their text; the one of the category chosen for automatic summaries gets
  text and a summary with no window open, the other only its text.
download (only with --only download: about 2.7 GB from the internet): Моделі, Qwen3.5 4B, «Завантажити»; «Скасувати»
  midway leaves nothing behind; downloaded again to the end, it is ready and the summary page offers it; «Видалити»
  removes it.
emoji (only with --only emoji: about 290 MB from the internet): Текст, «До моделі», «Завантажити»; the menu switches emoji on
  and off, the model comes into the memory and leaves it; «Видалити» while it is in use removes it.

Everything lives in a temporary folder with settings and records of its own, removed at the end, also on failure. The
sounds go to the virtual cable (VB-CABLE, MOVO_PLAY_TO), where nobody hears them; without one the calls and the player
are skipped, --aloud plays them on the default device at about 8 % of full level. --shots keeps a picture of the window for every failed check.
"""
import argparse
import array
import ctypes
import ctypes.wintypes as wt
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_app  # noqa: E402
from check_app import ROOT, VERSION, until, windows_of  # noqa: E402

DIALOG = ROOT / "samples" / "dialog" / "uk-d2"
EXAMPLES = ROOT / "target" / "release" / "examples"
PERSON = "Олекса \"C:\\нова\" О'Ніл"
WRITE = "David Payne \"C:\\нова\" <b class='x'>м'ята</b>"
CALLER = "movo-test-call"
SILENT = "CABLE Input"
u, g, k = check_app.u, ctypes.windll.gdi32, ctypes.windll.kernel32
u.GetDC.restype = g.CreateCompatibleDC.restype = wt.HDC
u.GetDC.argtypes = [wt.HWND]
u.ReleaseDC.argtypes = [wt.HWND, wt.HDC]
g.CreateCompatibleDC.argtypes = g.DeleteDC.argtypes = [wt.HDC]
g.CreateCompatibleBitmap.restype = wt.HBITMAP
g.CreateCompatibleBitmap.argtypes = [wt.HDC, ctypes.c_int, ctypes.c_int]
g.SelectObject.argtypes = [wt.HDC, wt.HGDIOBJ]
g.DeleteObject.argtypes = [wt.HGDIOBJ]
g.GetDIBits.argtypes = [wt.HDC, wt.HBITMAP, wt.UINT, wt.UINT, ctypes.c_void_p, ctypes.c_void_p, wt.UINT]
u.PrintWindow.argtypes = [wt.HWND, wt.HDC, wt.UINT]
k.OpenThread.restype = k.OpenProcess.restype = wt.HANDLE
k.WaitForSingleObject.argtypes = [wt.HANDLE, wt.DWORD]
u.GetDlgItem.restype = wt.HWND
k.SuspendThread.argtypes = k.ResumeThread.argtypes = k.CloseHandle.argtypes = [wt.HANDLE]

# places in the window, pixels at 100 %
RECORDS, PEOPLE, AGENTS, SWAPS = (70, 56), (70, 91), (70, 126), (70, 294)
FIRST_RECORD = (310, 150)
AGAIN, AGAIN_START = (931, 109), (908, 171)
SECOND_CHANGE_OLD, SAVE_CHOSEN = (565, 325), (880, 562)
FIRST_SPEAKER, ADD_PERSON = (505, 67), (570, 143)
SEARCH = (300, 79)
LINE_20S, PLAY, FORWARD_10, SPEED = (770, 379), (697, 560), (738, 560), (905, 560)
FIRST_PERSON, WORK_OF_PERSON = (300, 121), (501, 112)
ACCESS, WORK_READ_NAME = (898, 89), (847, 203)
ADD_SWAP = (884, 29)
OFFER_YES = (262, 75)
SUMMARY_TAB, MAKE_SUMMARY, STOP_SUMMARY = (539, 109), (697, 378), (894, 164)
# «Спробувати ще раз» after a failure
TRY_AGAIN = (868, 187)
# «Зробити ще раз»: the button, then «Швидко»
SUMMARY_AGAIN = [(931, 109), (830, 144)]
# «Надіслати» in the question before a text goes to a server
SEND = (680, 377)
# Моделі, «Сервер для підсумків»: its row, «Від’єднати» with the names' switch above it, «Під’єднати» under one server found
SERVER_ROW, DISCONNECT, CONNECT = (290, 240), (511, 361), (505, 470)
# the trash in the line of the model's name, then «Так, видалити» there
MODELS_PAGE, QWEN, DOWNLOAD, CANCEL, DELETE_MODEL, DELETE_YES = (70, 427), (290, 183), (483, 318), (490, 344), (931, 29), (862, 29)


# Система: «Змінити…», then «Перенести» and «Гаразд» in the window of the move
SYSTEM_PAGE, CHANGE_DATA, MOVE_DATA, MOVED_OK = (70, 463), [(752, 363), (565, 367)], (697, 424), (710, 343)
STOP_MOVE = (699, 363)

# Текст: «До моделі»; Моделі: the emoji's one
TEXT_PAGE, TO_MODEL = (70, 225), (870, 135)
DOWNLOAD_EMOJI = (483, 264)

MODELS: Path | None = None
# summary_model::BUILT_IN of the program
BUILT_IN = False


class Movo:
    """The copy under check: its folder, its process, its window."""

    def __init__(self, source: Path, tmp: Path, shots: Path | None, sound: bool):
        self.home, self.records, self.shots, self.sound = tmp / "app", tmp / "records", shots, sound
        shutil.copytree(source, self.home)
        self.records.mkdir()
        self.env = {**os.environ, "MOVO_RECORDS_DIR": str(self.records), "MOVO_SEPARATE": "1"}
        self.env.pop("MOVO_QUIET_WINDOWS", None)  # a window off the screen draws nothing
        self.proc: subprocess.Popen | None = None
        self.write("movo.json", {"trigger": "key:135", "lang": "uk", "ui_language": "uk", "records_offer": True,
                                 "records_keep_audio": True, "records_live_text": False, "beep": False, "check_updates": False,
                                 "auto_update": False, "last_seen_version": VERSION})

    def write(self, name: str, value):
        (self.home / name).write_text(value if isinstance(value, str) else json.dumps(value, ensure_ascii=False), encoding="utf-8")

    def start(self) -> bool:
        self.proc = subprocess.Popen([str(self.home / "movo.exe")], env=self.env, cwd=self.home, stdout=subprocess.DEVNULL,
                                     stderr=subprocess.DEVNULL)
        return bool(until(lambda: self.windows("movo-tray"), 30))

    def windows(self, cls: str, title: str | None = None) -> list[int]:
        return windows_of(self.proc.pid, cls, title) if self.proc else []

    def menu(self, line: int):
        for h in self.windows("movo-tray"):
            u.PostMessageW(h, 0x0111, line, 0)

    def window(self) -> int | None:
        return next(iter(self.windows("Window Class", "Movo")), None)

    def offer(self) -> int | None:
        return next((h for h in self.windows("Window Class", "movo-offer") if u.IsWindowVisible(h)), None)

    def open(self) -> bool:
        self.menu(10)
        ok = bool(until(self.window, 10))
        time.sleep(1)
        return ok

    def quit(self):
        self.menu(3)
        if self.proc:
            try:
                self.proc.wait(15)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(5)
            self.proc = None

    def click(self, *places, window: int | None = None):
        for x, y in places:
            h, at = window or self.window(), y << 16 | x
            for message, keys in ((0x200, 0), (0x201, 1), (0x202, 0)):
                u.PostMessageW(h, message, keys, at)
                time.sleep(0.1)
            time.sleep(0.6)  # what unfolds has unfolded

    def type(self, text: str):
        h = self.window()
        thread = k.OpenThread(2, False, u.GetWindowThreadProcessId(h, None))
        for c in text:
            # the window takes a key and its character as one only when both are there
            k.SuspendThread(thread)
            for message, what, how in ((0x100, 0xE7, 1), (0x102, ord(c), 1), (0x101, 0xE7, 0xC0000001)):
                u.PostMessageW(h, message, what, how)
            k.ResumeThread(thread)
            time.sleep(0.03)
        k.CloseHandle(thread)
        time.sleep(0.5)

    def picture(self) -> tuple[int, int, bytes] | None:
        h = self.window()
        if not h:
            return None
        r = wt.RECT()
        u.GetClientRect(h, ctypes.byref(r))
        screen = u.GetDC(None)
        dc, bitmap = g.CreateCompatibleDC(screen), g.CreateCompatibleBitmap(screen, r.right, r.bottom)
        old = g.SelectObject(dc, bitmap)
        u.PrintWindow(h, dc, 3)  # PW_CLIENTONLY | PW_RENDERFULLCONTENT
        head = (ctypes.c_uint32 * 10)(40, r.right, -r.bottom & 0xFFFFFFFF, 1 | 32 << 16)
        pixels = ctypes.create_string_buffer(r.right * r.bottom * 4)
        g.GetDIBits(dc, bitmap, 0, r.bottom, pixels, head, 0)
        g.SelectObject(dc, old)
        g.DeleteObject(bitmap)
        g.DeleteDC(dc)
        u.ReleaseDC(None, screen)
        return r.right, r.bottom, pixels.raw

    def part(self, x: int, y: int, w: int, h: int) -> bytes:
        """The pixels of a part of the window, to see whether it changed."""
        width, _, pixels = self.picture() or (0, 0, b"")
        return b"".join(pixels[(row * width + x) * 4:(row * width + x + w) * 4] for row in range(y, y + h))

    def check(self, ok: bool, name: str):
        check_app.check(bool(ok), name)
        if not ok and self.shots and (shot := self.picture()):
            self.keep(shot, str(len(check_app.fails)))

    def keep(self, shot: tuple[int, int, bytes], name: str):
        from rgba_to_png import png
        w, h, bgra = shot
        rgba = bytearray(bgra)
        rgba[0::4], rgba[2::4] = bgra[2::4], bgra[0::4]
        rgba[3::4] = b"\xff" * (w * h)
        self.shots.mkdir(parents=True, exist_ok=True)
        (self.shots / f"{name}.png").write_bytes(png(w, h, bytes(rgba)))

    def cli(self, *args: str) -> subprocess.CompletedProcess:
        return subprocess.run([str(self.home / "movo-cli.exe"), *args], env=self.env, capture_output=True, text=True,
                              encoding="utf-8", timeout=30)

    def hear(self, seconds: float, out: Path) -> array.array:
        """What it plays now, 16 kHz."""
        subprocess.run([str(EXAMPLES / "hear.exe"), str(self.proc.pid), str(seconds), str(out)], check=True, timeout=seconds + 20)
        rate, sound = samples(out)
        return sound[:: rate // 16000]


def samples(f: Path) -> tuple[int, array.array]:
    with wave.open(str(f)) as w:
        return w.getframerate(), array.array("h", w.readframes(w.getnframes()))


def save(f: Path, sound) -> Path:
    with wave.open(str(f), "wb") as w:
        w.setparams((1, 2, 16000, 0, "NONE", ""))
        w.writeframes(array.array("h", sound).tobytes())
    return f


def loudness(sound, step: float) -> list[float]:
    """The mean level of each `step` samples."""
    n = int(len(sound) / step)
    return [sum(map(abs, sound[int(i * step):int((i + 1) * step)])) / step for i in range(n)]


def place_in(heard, whole, speed: float = 1.0) -> tuple[float, float]:
    """Where in `whole` (seconds) `heard` is from, and how alike they are (correlation of loudness, 20 ms)."""
    a, b = loudness(heard, 320), loudness(whole, 320 * speed)
    n, best = len(a), (0.0, 0.0)
    if n < 25 or max(a) < 5:
        return best
    ma = sum(a) / n
    da = [v - ma for v in a]
    va = sum(v * v for v in da)
    for at in range(len(b) - n):
        part = b[at:at + n]
        mb = sum(part) / n
        vb = sum((v - mb) ** 2 for v in part)
        if vb and (r := sum(x * y for x, y in zip(da, part)) / (va * vb) ** 0.5) > best[0]:
            best = r, at * 0.02 * speed
    return best[1], best[0]


def read(f: Path) -> dict:
    """A JSON file the program may be replacing right now."""
    for _ in range(20):
        try:
            return json.loads(f.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            time.sleep(0.05)
    return {}


def records(m: Movo, tmp: Path):
    _, them = samples(DIALOG / "them.wav")
    k8 = 0.08 * 32767 / max(map(abs, them))
    quiet = array.array("h", (int(v * k8) for v in them))
    silence = save(tmp / "silence.wav", [(i * 7919) % 7 - 3 for i in range(len(them))])
    rec = m.records / "2026-12-19_10-00-00"
    r = subprocess.run([str(m.home / "movo.exe"), "--record-feed", str(rec), "--me", str(silence), "--them", str(DIALOG / "them.wav"),
                        "--keep-audio", "--lang", "uk"], env=m.env, capture_output=True, timeout=240)
    text = lambda: (rec / "record.md").read_text(encoding="utf-8")  # noqa: E731
    m.check(r.returncode == 0 and "Дейвід Пейн" in text() and "**Я:**" not in text(), "a conversation becomes text, a silent microphone none")
    first = text()

    # replacements, comparison
    m.write("replacements.json", {"version": 1, "dictation": True, "records": True, "list": [
        {"heard": ["дейвід пейн", "девід пейн"], "write": WRITE}, {"heard": ["Грімо"], "write": "Grimaud"}]})
    m.check(m.start() and m.open(), "it starts and opens its window")
    u.ShowWindow(m.window(), 6)  # SW_MINIMIZE
    until(lambda: u.IsIconic(m.window()), 5)
    m.open()
    m.check(until(lambda: not u.IsIconic(m.window()), 5), "a minimized window comes back when it is opened again")
    m.click(FIRST_RECORD, AGAIN, AGAIN_START)
    m.check(until(lambda: (rec / "new.json").is_file(), 120), "processed again: the new text waits for a choice")
    m.check(text() == first, "the old text stays until then")
    time.sleep(1.5)
    m.click(SECOND_CHANGE_OLD, SAVE_CHOSEN)
    until(lambda: not (rec / "new.json").exists(), 10)
    now = text()
    m.check(WRITE in now and "Дейвід Пейн" not in now, "the replacement is written as the user wrote it, to the letter")
    m.check(now.count("Грімо") == 1 and now.count("Grimaud") == 1, "only the refused change keeps the old word")

    # people
    m.click(FIRST_SPEAKER)
    m.type(PERSON)
    m.click(ADD_PERSON)
    book = m.records / "people.json"
    until(book.is_file, 5)
    people = read(book).get("people", [])
    m.check([p["name"] for p in people] == [PERSON], "a speaker becomes a person, the name kept to the letter")
    meta = lambda: read(rec / "meta.json")  # noqa: E731
    m.check(PERSON in meta().get("names", {}).values() and meta().get("people"), "the record knows who speaks")
    m.click(PEOPLE, FIRST_PERSON, WORK_OF_PERSON)
    work = next((c["id"] for c in read(book).get("categories", []) if c["name"] == "Робота"), None)
    m.check(until(lambda: read(book)["people"][0]["categories"] == [work], 5), "the person gets a category")

    # agents
    m.check(m.cli("list").returncode == 1, "an agent gets nothing before access is on")
    m.click(AGENTS, ACCESS)
    m.check(until(lambda: '"total": 0' in m.cli("list").stdout, 5), "access on, nothing opened: no records")
    m.click(WORK_READ_NAME)
    m.check(until(lambda: rec.name in m.cli("list").stdout, 5), "the opened category shows its record")
    said = m.cli("read", rec.name).stdout
    m.check(WRITE in said and PERSON in said, "an agent reads the text and the names to the letter")
    title = "План \"C:\\нова\" <b class='x'>м'ята</b>"
    m.check(m.cli("title", rec.name, title).returncode == 0 and meta().get("title") == title, "an agent names the record")
    m.click(ACCESS)
    m.check(until(lambda: m.cli("read", rec.name).returncode == 1, 5), "access off: nothing again")

    # search
    m.click(RECORDS, SEARCH)
    there = m.part(190, 130, 244, 60)
    m.type("немаєтакогослова")
    m.check(until(lambda: m.part(190, 130, 244, 60) != there, 5), "a search for what is nowhere hides the record")
    m.quit()

    # the player, on a quiet copy of the sound
    if not m.sound:
        print(f"SKIP the player: no output «{SILENT}» to play to unheard", flush=True)
        return
    save(rec / "them.wav", quiet)
    m.check(m.start() and m.open(), "it starts again")
    m.click(FIRST_RECORD)
    out = tmp / "heard.wav"
    m.click(LINE_20S)
    at, like = place_in(m.hear(3, out), quiet)
    m.check(like > 0.9 and 14 <= at <= 32, f"a click on a line plays from it (heard from {at:.1f} s, likeness {like:.2f})")
    m.click(FORWARD_10, FORWARD_10)  # past the silence where the other side of this call speaks
    now, like = place_in(m.hear(3, out), quiet)
    m.check(like > 0.9 and 20 < now - at < 34, f"10 seconds forward, twice ({now - at:.1f} s on, the listening included, likeness {like:.2f})")
    m.click(SPEED)
    at, like = place_in(m.hear(4, out), quiet, 1.5)
    m.check(like > 0.75 and at > now, f"1.5× plays faster (likeness {like:.2f})")
    m.click(PLAY)
    m.check(max(map(abs, m.hear(1, out)), default=0) < 20, "the pause is silent")
    m.quit()


class Call:
    """`fake_call` under a name of its own."""

    def __init__(self, tmp: Path, *args: str):
        exe = tmp / f"{CALLER}.exe"
        if not exe.exists():
            shutil.copy(EXAMPLES / "fake_call.exe", exe)
        self.proc = subprocess.Popen([str(exe), *args], stdout=subprocess.PIPE, text=True)
        self.said: dict[str, float] = {}

    def when(self, what: str) -> float:
        """Waits for its line; the time it came."""
        while what not in self.said and (line := self.proc.stdout.readline()):
            t, w = line.split()
            self.said[w] = float(t)
        return self.said.get(what, 0.0)

    def end(self):
        self.proc.kill()
        self.proc.wait(5)


def calls(m: Movo, tmp: Path):
    if not m.sound:
        print(f"SKIP calls: no output «{SILENT}» to play to unheard", flush=True)
        return
    _, them = samples(DIALOG / "them.wav")
    k8 = 0.08 * 32767 / max(map(abs, them))
    # 11-30 s of it: the others speak without the long gaps of the silent side
    sound = save(tmp / "call.wav", (int(v * k8) for v in them[int(11.4 * 16000):int(30.2 * 16000)]))
    m.check(m.start(), "it starts")
    if until(m.offer, 6):
        print("SKIP calls: another program is in a call now", flush=True)
        return m.quit()
    newest = lambda: max((d for d in m.records.iterdir() if (d / "meta.json").is_file()), default=None, key=lambda d: d.name)  # noqa: E731
    state = lambda: read(newest() / "meta.json").get("state") if newest() else None  # noqa: E731
    before = set(m.records.iterdir())
    c = None
    try:
        # offered, recorded, over
        c = Call(tmp, str(sound), "--quiet", "8", "--talk", "18", "--stay", "25")
        c.when("mic")
        m.check(not until(m.offer, 7), "a program only on the microphone is no call")
        began = c.when("sound")
        card = until(m.offer, 10)
        m.check(card, f"the call is offered {time.time() - began:.1f} s after its sound began")
        if not card:
            return
        time.sleep(0.5)
        m.click(OFFER_YES, window=card)
        started = until(lambda: set(m.records.iterdir()) - before and state() == "recording", 5)
        m.check(started, "«Записати» starts the recording")
        shown = [h for h in m.windows("Window Class", "tinyasr-pill") + [card] if u.IsWindow(h)]
        m.check(len(shown) == 2 and not any(u.GetWindowLongW(h, -20) & 0x40000 for h in shown), "neither the pill nor the prompt has a button on the taskbar")
        if not started:
            return
        over = c.when("over")
        m.check(until(lambda: state() not in (None, "recording"), 14), f"the recording stops {time.time() - over:.1f} s after the call")
        m.check(c.proc.poll() is None, "the program itself was still open")
        m.check(until(lambda: state() == "done", 90), "its text is made")
        rec = newest()
        meta, text = read(rec / "meta.json"), (rec / "record.md").read_text(encoding="utf-8") if state() == "done" else ""
        m.check((meta.get("app"), meta.get("source")) == (CALLER, "process"), "only the program's sound is recorded, under its name")
        m.check("справа серйозна" in text.lower() or "оступись" in text.lower(), "the other side's words are in the text")
        c.end()

        # by hand, before anybody speaks
        before = set(m.records.iterdir())
        c = Call(tmp, str(sound), "--quiet", "6", "--talk", "12", "--stay", "25")
        c.when("mic")
        time.sleep(4)  # Movo reads who is on the microphone at least every 3 s
        m.menu(5)
        m.check(until(lambda: set(m.records.iterdir()) - before and state() == "recording", 5), "a recording started by hand before the sound")
        over = c.when("over")
        m.check(state() == "recording" and not m.offer(), "goes on through the call and is not offered again")
        m.check(until(lambda: state() not in (None, "recording"), 14), f"and stops {time.time() - over:.1f} s after it")
        until(lambda: state() == "done", 90)
    finally:
        if c:
            c.end()
        m.quit()


def broken(m: Movo, _tmp: Path):
    m.write("replacements.json", "{ зламано")
    m.start()
    m.open()
    m.click(SWAPS, ADD_SWAP)
    m.type("слово")
    m.click(RECORDS)
    m.check((m.home / "replacements.json").read_text(encoding="utf-8") == "{ зламано", "a broken list of replacements is kept as it is")
    m.quit()


TALK = """# Запис

`00:00:00` **Мовець 1:** Доброго ранку. Почнімо з випуску: коли віддаємо збірку?
`00:00:06` **Мовець 2:** Вирішили, що в четвер. Встановлювач перевірено на двох комп'ютерах.
`00:00:13` **Мовець 1:** Домовились, випуск у четвер. Хто напише тексти сторінки завантаження?
`00:00:20` **Мовець 2:** Я напишу тексти до середи.
`00:00:26` **Мовець 1:** Добре. А я завтра зранку зроблю нові знімки екрана і надішлю тобі.
`00:00:34` **Мовець 2:** Ще не ясно, чи перекладаємо сторінку польською. Повернемося до цього наступного тижня.
"""


def servers(m: Movo) -> int:
    """The model processes of this copy."""
    out = subprocess.run(["powershell", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='llama-server.exe'\""
                          f" | Where-Object ParentProcessId -eq {m.proc.pid} | ForEach-Object ProcessId"],
                         capture_output=True, text=True, timeout=30).stdout
    return len(out.split())


class Answers(ThreadingHTTPServer):
    """Ollama that writes one summary for whatever is asked, `slow` seconds later; `asked` keeps the questions.
    `passes`: an aggregator with the same words instead."""

    def __init__(self, port: int = 0, passes: bool = False):
        self.asked, self.slow, self.left, self.passes = [], 0.0, 0, passes
        text = json.dumps({"about": "Випуск у четвер", "decisions": [{"text": "Віддати збірку в четвер", "who": "", "due": "", "lines": [2]}],
                           "tasks": [{"text": "Написати тексти", "who": "Мовець 2", "due": "до середи", "lines": [4]},
                                     {"text": "Зробити знімки", "who": "Мовець 1", "due": "завтра", "lines": [5]}], "questions": []}, ensure_ascii=False)
        said = {"choices": [{"message": {"content": text}, "finish_reason": "stop"}]}

        class H(BaseHTTPRequestHandler):
            def log_message(self, *_):
                pass

            def do_GET(self):
                if self.path == "/v1/models":
                    more = {"local": False} if self.server.passes else {}
                    self.answer({"object": "list", "data": [{"id": "stand-in", "object": "model", "owned_by": "library", **more}]})
                elif self.path == "/api/tags" and not self.server.passes:
                    self.answer({"models": [{"name": "stand-in", "digest": "a1"}]})
                else:
                    self.answer({})

            def do_POST(self):
                self.server.asked.append(self.rfile.read(int(self.headers["Content-Length"])).decode("utf-8"))
                end = time.time() + self.server.slow
                self.connection.settimeout(0.1)
                while time.time() < end:
                    try:
                        if not self.connection.recv(1):
                            self.server.left += 1
                            return
                    except TimeoutError:
                        pass
                self.answer(said)

            def answer(self, said: dict):
                body = json.dumps(said).encode()
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        super().__init__(("127.0.0.1", port), H)
        self.daemon_threads = True
        threading.Thread(target=self.serve_forever, daemon=True).start()


def talk(m: Movo) -> Path:
    """An invented conversation among the records; one of its two people has a name."""
    rec = m.records / "2026-12-19_10-00-00"
    rec.mkdir()
    (rec / "record.md").write_text(TALK, encoding="utf-8", newline="\n")
    meta = {"version": 1, "started": "2026-12-19T08:00:00Z", "app": "Zoom", "source": "process", "duration_s": 40, "state": "done",
            "speakers": 2, "names": {"speaker:2": "Олена"}}
    (rec / "meta.json").write_text(json.dumps(meta, ensure_ascii=False), encoding="utf-8")
    return rec


def summary(m: Movo, _tmp: Path):
    made = talk(m) / "summary.json"
    server = Answers(passes=True)
    try:
        # it may send the text further, so it is asked about
        connected = {"service": "own", "address": f"http://127.0.0.1:{server.server_port}/v1", "models": {"own": {"id": "stand-in"}}, "ports": [server.server_port]}
        m.write("movo.json", {**read(m.home / "movo.json"), "summary_server": connected})
        server.slow = 60
        m.start()
        m.open()
        m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
        time.sleep(1.5)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-question")
        m.check(not server.asked, "«Зробити підсумок» asks first and sends nothing")
        m.click(SEND)
        m.check(until(lambda: server.asked, 10), "«Надіслати» sends the text")
        m.check("четвер" in server.asked[0] and "Олена" not in server.asked[0], "the talk is in it, the name is not")
        m.click(STOP_SUMMARY)
        m.check(until(lambda: server.left, 10) and not made.exists(), "«Скасувати» ends the request")
        server.slow = 0
        m.click(MAKE_SUMMARY)
        m.check(until(made.is_file, 20) and len(server.asked) == 2, "asked again, it is made without a question, by one request")
        s = read(made)
        m.check([p["at"] for p in s["decisions"] + s["tasks"]] == [[6], [20], [26]], "each point leads to its line of the text")
        m.check(s.get("by") and "speaker:2" in json.dumps(s["tasks"]), f"the server is named, the person is the record's again: {s.get('by')}")
        time.sleep(1)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary")
        server.slow = 5
        m.click(*SUMMARY_AGAIN)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-again")
        m.check(until(lambda: len(server.asked) == 3, 10), "«Зробити ще раз» asks the server again")
        time.sleep(7)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-again-same")
        server.slow = 0
        # Моделі: disconnected, then the same server found by Movo as a program known to keep texts here
        saved = lambda: read(m.home / "movo.json")["summary_server"]  # noqa: E731
        m.click(MODELS_PAGE, SERVER_ROW)
        time.sleep(1)
        server.passes = False
        m.click(DISCONNECT)
        m.check(until(lambda: not saved().get("service") and not saved().get("consent"), 5), "«Від’єднати» forgets the server and the consent")
        time.sleep(2)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "server-found")
        m.click(CONNECT)
        m.check(until(lambda: saved().get("service") == "own" and saved().get("engine") == "Ollama", 10), "found on this PC by itself, it is connected")
        m.check((saved().get("consent") or {}).get("local") is True and saved()["models"]["own"]["id"] == "stand-in", "with its model, and no question is left to ask")
        time.sleep(1)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "server-connected")
        old = made.read_bytes()
        m.quit()
        m.check(made.read_bytes() == old and read(m.home / "movo.json")["summary_server"]["consent"], "it stays after the program ends, and so does the consent")
        made.unlink()
        server.shutdown()
        server.server_close()
        m.start()
        m.open()
        m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
        time.sleep(4)
        m.check(not made.exists(), "a server that is gone makes nothing")
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-server-gone")
        m.click(TRY_AGAIN)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-server-gone-again")
        # its port taken by a program that sends texts on: found out before the text goes
        m.quit()
        server = Answers(server.server_port, passes=True)
        m.start()
        m.open()
        m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
        m.check(until(lambda: not saved().get("consent"), 10) and saved().get("engine") == "WR LLM Aggregator", "another program at the port: the consent is over")
        m.check(not server.asked and not made.exists(), "and it gets no text")
        time.sleep(1)
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary-server-changed")
    finally:
        m.quit()
        server.server_close()


def model(m: Movo, _tmp: Path):
    link = m.home / "models" / "qwen3.5-4b"
    link.parent.mkdir(exist_ok=True)
    subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(MODELS / link.name)], check=True, capture_output=True)
    try:
        made = talk(m) / "summary.json"
        m.start()
        m.open()
        m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
        m.check(until(lambda: servers(m), 20), "«Зробити підсумок» starts the model")
        m.click(STOP_SUMMARY)
        m.check(until(lambda: not servers(m), 10) and not made.exists(), "«Скасувати» ends it")
        t = time.time()
        m.click(MAKE_SUMMARY)
        m.check(until(made.is_file, 90), f"asked again, it is made in {time.time() - t:.0f} s")
        s = read(made)
        starts = {0, 6, 13, 20, 26, 34}
        points = [p for part in ("decisions", "tasks", "questions") for p in s.get(part, [])]
        m.check(s.get("about") and s.get("decisions") and len(s.get("tasks", [])) >= 2, "with what it is about, decisions and both tasks")
        m.check(points and all(p["at"] and set(p["at"]) <= starts for p in points), "each point leads to a line of the text")
        m.check(until(lambda: not servers(m), 10), "the model leaves the video card once it is done")
        if m.shots and (shot := m.picture()):
            m.keep(shot, "summary")
        old = made.read_bytes()
        m.quit()
        m.check(made.read_bytes() == old, "it stays after the program ends")
        made.unlink()
        m.start()
        m.open()
        m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
        until(lambda: servers(m), 20)
        pid = m.proc.pid
        m.proc.kill()
        m.proc.wait(5)
        m.check(until(lambda: not servers(m), 10), f"the program killed takes the model with it ({pid})")
        m.proc = None
        # a file of the user's own: its program comes with Qwen's, the same file
        own = MODELS.parent / "models" / "qwen4b.gguf"
        if own.is_file():
            engine = m.home / "models" / "gguf"
            engine.mkdir()
            shutil.copy(MODELS / link.name / "llama.zip", engine)
            ready = json.loads((MODELS / link.name / "ready.json").read_text(encoding="utf-8"))
            ready["version"], ready["files"] = "b13579", {"llama.zip": ready["files"]["llama.zip"]}
            (engine / "ready.json").write_text(json.dumps(ready), encoding="utf-8")
            settings = json.loads((m.home / "movo.json").read_text(encoding="utf-8"))
            m.write("movo.json", {**settings, "summary_model": "gguf", "summary_file": str(own)})
            made.unlink(missing_ok=True)
            m.start()
            m.open()
            m.click(FIRST_RECORD, SUMMARY_TAB, MAKE_SUMMARY)
            m.check(until(made.is_file, 120) and read(made).get("model") == "qwen4b", "a file of the user's own writes it")
        else:
            print(f"SKIP a file of the user's own: no {own}")
    finally:
        m.quit()
        os.rmdir(link)  # the link, before the folder goes


class Restarted:
    """The process Movo started itself, found by its exe."""

    def __init__(self, pid: int):
        self.pid = pid

    def wait(self, timeout: float):
        h = k.OpenProcess(0x100000, False, self.pid)  # SYNCHRONIZE
        if h:
            gone = k.WaitForSingleObject(h, int(timeout * 1000)) == 0
            k.CloseHandle(h)
            if not gone:
                raise subprocess.TimeoutExpired("movo.exe", timeout)

    def poll(self) -> int | None:
        try:
            self.wait(0)
        except subprocess.TimeoutExpired:
            return None
        return 0

    def kill(self):
        subprocess.run(["taskkill", "/F", "/PID", str(self.pid)], capture_output=True, timeout=20)


def movo_at(exe: Path, but: int) -> int | None:
    """The pid of the program at `exe`, other than `but`."""
    out = subprocess.run(["pwsh", "-NoProfile", "-Command", "Get-CimInstance Win32_Process -Filter \"Name='movo.exe'\" | ForEach-Object { \"$($_.ProcessId)|$($_.ExecutablePath)\" }"],
                         capture_output=True, text=True, encoding="utf-8", timeout=30).stdout
    for line in out.splitlines():
        pid, _, path = line.partition("|")
        if path and Path(path) == exe and int(pid) != but:
            return int(pid)
    return None


def choose_folder(m: Movo, folder: Path) -> bool:
    """Types `folder` into the system's folder dialog the program opened and presses its button."""
    dialog = until(lambda: next((h for h in m.windows("#32770") if u.IsWindowVisible(h)), None), 15)
    if not dialog:
        return False
    time.sleep(1)
    edits = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(h, _):
        name = ctypes.create_unicode_buffer(32)
        u.GetClassNameW(h, name, 32)
        if name.value == "Edit" and u.IsWindowVisible(h):
            edits.append(h)
        return True

    u.EnumChildWindows(dialog, each, 0)
    if not edits:
        return False
    u.SendMessageW(edits[-1], 0x000C, 0, ctypes.c_wchar_p(str(folder)))  # WM_SETTEXT
    u.PostMessageW(u.GetDlgItem(dialog, 1), 0x00F5, 0, 0)  # BM_CLICK
    return bool(until(lambda: not u.IsWindow(dialog), 10))


def tree(folder: Path) -> dict[str, bytes]:
    return {f.relative_to(folder).as_posix(): f.read_bytes() for f in folder.rglob("*") if f.is_file()} if folder.is_dir() else {}


def data(m: Movo, tmp: Path):
    # never the person's own folders: the usual place is in here too
    m.env["APPDATA"] = str(tmp / "appdata")
    usual = tmp / "appdata" / "Movo"
    text = "Привіт, «світ» 'x' \"y\" C:\\нова <b class=\"x\">м'ята</b>"
    put = {m.records / "2026-12-01_10-00-00" / "meta.json": json.dumps({"started": "2026-12-01T08:00:00Z", "title": text}, ensure_ascii=False).encode(),
           m.records / "2026-12-01_10-00-00" / "text.md": text.encode(),
           m.records / "access.json": b'{"version": 1, "on": true, "categories": {}, "people": {}, "limits": {}}',
           m.home / "models" / "qwen3.5-4b" / "weights.bin": os.urandom(30 * 2**20),
           usual / "dictations" / "a.txt": text.encode()}
    for f, b in put.items():
        f.parent.mkdir(parents=True, exist_ok=True)
        f.write_bytes(b)
    want = {**{f"records/{n}": b for n, b in tree(m.records).items()}, "models/qwen3.5-4b/weights.bin": put[m.home / "models" / "qwen3.5-4b" / "weights.bin"],
            "dictations/a.txt": text.encode()}
    shipped = {n: b for n, b in tree(m.home / "models").items() if not n.startswith("qwen3.5-4b/")}
    m.start()
    m.open()
    m.click(SYSTEM_PAGE)
    olds = [m.records, m.home / "models" / "qwen3.5-4b", usual / "dictations"]
    for i, to in enumerate((tmp / "Дані Movo 'x'", tmp / "інша папка")):
        to.mkdir()
        m.click(CHANGE_DATA[i])
        m.check(choose_folder(m, to), f"{i + 1}: a folder is chosen in the system's dialog")
        time.sleep(1.5)
        if m.shots and (shot := m.picture()):
            m.keep(shot, f"data-ask-{i + 1}")
        old = m.proc.pid
        m.click(MOVE_DATA)
        m.check(until(lambda: read(m.home / "movo.json").get("data_dir") == str(to), 60), f"{i + 1}: the settings name the new folder")
        pid = until(lambda: movo_at(m.home / "movo.exe", old), 40)
        m.check(pid, f"{i + 1}: Movo starts again by itself")
        if not pid:
            return
        m.proc = Restarted(pid)
        until(m.window, 20)
        m.check(until(lambda: read(m.home / "movo.json").get("data_old") == [], 20), f"{i + 1}: nothing is left for a later start")
        got = tree(to)
        m.check(all(got.get(n) == b for n, b in want.items()), f"{i + 1}: every file is there byte for byte ({len(want)} files)")
        m.check(shipped and tree(m.home / "models") == shipped, f"{i + 1}: the model that came with the program stays")
        m.check(not any(o.exists() for o in olds), f"{i + 1}: the old folders are gone")
        said = m.cli("list")
        m.check(said.returncode == 0 and '"total"' in said.stdout, f"{i + 1}: movo-cli reads the moved records")
        time.sleep(1.5)
        if m.shots and (shot := m.picture()):
            m.keep(shot, f"data-moved-{i + 1}")
        m.click(MOVED_OK)
        time.sleep(1)
        if m.shots and (shot := m.picture()):
            m.keep(shot, f"data-after-{i + 1}")
        olds = [to / n for n in ("records", "models", "dictations")]


def data_stop(m: Movo, tmp: Path):
    """A move given up midway, then one asked for during a recording."""
    m.env["APPDATA"] = str(tmp / "appdata")
    usual, rules = tmp / "appdata" / "Movo", b'{"version": 1, "on": true, "categories": {}, "people": {}, "limits": {}}'
    (usual / "dictations").mkdir(parents=True)
    for i in range(12000):  # many small files take long enough to press «Скасувати»
        (usual / "dictations" / f"{i:05}.txt").write_text(f"слово {i}", encoding="utf-8")
    (m.records / "access.json").write_bytes(rules)
    want = {**{f"records/{n}": b for n, b in tree(m.records).items()}, **{f"dictations/{n}": b for n, b in tree(usual / "dictations").items()}}
    here = lambda: {**{f"records/{n}": b for n, b in tree(m.records).items()}, **{f"dictations/{n}": b for n, b in tree(usual / "dictations").items()}}  # noqa: E731
    settings = lambda: read(m.home / "movo.json")  # noqa: E731
    m.start()
    m.open()
    old = m.proc.pid
    to = tmp / "нова папка"
    to.mkdir()

    m.click(SYSTEM_PAGE, CHANGE_DATA[0])
    m.check(choose_folder(m, to), "a folder is chosen")
    time.sleep(1.5)
    x, y = MOVE_DATA
    for message, keys in ((0x200, 0), (0x201, 1), (0x202, 0)):  # `click` would wait past the start
        u.PostMessageW(m.window(), message, keys, y << 16 | x)
        time.sleep(0.05)
    began = until(lambda: len(list(to.rglob("*.txt"))) > 100, 20)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "data-moving")
    m.check(began, "the copy runs")
    m.click(STOP_MOVE)
    m.check(until(lambda: not any(to.iterdir()), 30), "«Скасувати» midway: the new folder is empty again")
    time.sleep(1)
    m.check(here() == want, f"every file is where it was ({len(want)})")
    m.check(not settings().get("data_dir") and not settings().get("data_old") and m.proc.poll() is None, "Movo goes on with the old folder")

    # during a recording
    m.menu(5)
    recs = lambda: [d for d in m.records.iterdir() if (d / "meta.json").is_file()]  # noqa: E731
    state = lambda: read(recs()[0] / "meta.json").get("state") if recs() else None  # noqa: E731
    m.check(until(lambda: state() == "recording", 10), "a recording runs")
    m.open()
    m.click(SYSTEM_PAGE, CHANGE_DATA[0])
    m.check(choose_folder(m, to), "a folder is chosen meanwhile")
    time.sleep(1.5)
    m.click(MOVE_DATA)
    time.sleep(3)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "data-waiting")
    m.check(state() == "recording" and not any(to.iterdir()) and not settings().get("data_dir"), "the move waits, the recording goes on")
    name = recs()[0].name
    m.menu(5)
    m.check(until(lambda: settings().get("data_dir") == str(to), 120), "the recording over and written down, the move starts by itself")
    pid = until(lambda: movo_at(m.home / "movo.exe", old), 40)
    m.check(pid, "Movo starts again by itself")
    if not pid:
        return
    m.proc = Restarted(pid)
    until(m.window, 20)
    until(lambda: settings().get("data_old") == [], 60)
    got = tree(to)
    m.check(all(got.get(n) == b for n, b in want.items()), "every file is in the new folder byte for byte")
    m.check(read(to / "records" / name / "meta.json").get("state") in ("done", "failed"), f"the recording too, finished ({read(to / 'records' / name / 'meta.json').get('state')})")
    m.check(not m.records.exists() and not (usual / "dictations").exists(), "the old folders are gone")


def auto(m: Movo, tmp: Path):
    """Two recordings a crash left without text: the one of a chosen category gets its summary by itself."""
    link = m.home / "models" / "qwen3.5-4b"
    subprocess.run(["cmd", "/c", "mklink", "/J", str(link), str(MODELS / link.name)], check=True, capture_output=True)
    try:
        _, them = samples(DIALOG / "them.wav")
        part = save(tmp / "part.wav", them[int(11 * 16000):int(60 * 16000)])
        silence = save(tmp / "silence.wav", [(i * 7919) % 7 - 3 for i in range(49 * 16000)])
        (m.records / "people.json").write_text(json.dumps({"version": 1, "next": 3, "categories": [{"id": 1, "name": "Робота"}, {"id": 2, "name": "Дім"}], "people": []}, ensure_ascii=False), encoding="utf-8")
        (m.records / "summaries.json").write_text(json.dumps({"version": 1, "detailed": False, "categories": [1], "people": {}}), encoding="utf-8")
        recs = {}
        for name, category in (("2026-12-19_10-00-00", 1), ("2026-12-19_11-00-00", 2)):
            rec = recs[category] = m.records / name
            subprocess.run([str(m.home / "movo.exe"), "--record-feed", str(rec), "--me", str(silence), "--them", str(part), "--keep-audio", "--no-pass", "--lang", "uk"],
                           env=m.env, capture_output=True, timeout=120)
            meta = read(rec / "meta.json")
            (rec / "meta.json").write_text(json.dumps({**meta, "categories": [category]}, ensure_ascii=False), encoding="utf-8")
        state = lambda c: read(recs[c] / "meta.json").get("state")  # noqa: E731
        m.check(all(state(c) != "done" for c in recs), "two recordings wait for their text")
        m.start()
        m.check(until(lambda: all(state(c) == "done" for c in recs), 180), "both get it, no window open")
        made = recs[1] / "summary.json"
        t = time.time()
        m.check(until(made.is_file, 120), f"the chosen category's gets its summary by itself, {time.time() - t:.0f} s after the text")
        m.check(made.is_file() and read(made).get("about"), "with what it is about")
        time.sleep(5)
        m.check(not (recs[2] / "summary.json").exists() and not servers(m), "the other category's gets none, and no model is left running")
    finally:
        m.quit()
        os.rmdir(link)  # the link, before the folder goes


def size_of(folder: Path) -> int:
    return sum(f.stat().st_size for f in folder.rglob("*") if f.is_file()) if folder.is_dir() else 0


def download(m: Movo, _tmp: Path):
    folder = m.home / "models" / "qwen3.5-4b"
    m.start()
    m.open()
    m.click(MODELS_PAGE, QWEN)
    time.sleep(1)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "models-qwen")
    m.click(DOWNLOAD)
    m.check(until(lambda: size_of(folder) > 100 * 2**20, 120), "«Завантажити» downloads it")
    if m.shots and (shot := m.picture()):
        m.keep(shot, "models-downloading")
    m.click(CANCEL)
    parts = lambda: list(folder.glob("*.part"))  # noqa: E731
    m.check(until(lambda: not parts(), 30), "«Скасувати» stops it; the file it was getting is deleted")
    kept = size_of(folder)
    time.sleep(3)
    m.check(size_of(folder) == kept, f"nothing more comes after it ({kept // 2**20} MB of whole files stay for later)")
    t = time.time()
    m.click(CANCEL)  # «Продовжити завантаження», under the bar of what is there
    m.check(until(lambda: (folder / "model.gguf").is_file(), 1800), f"downloaded again, it is whole in {time.time() - t:.0f} s")
    time.sleep(2)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "models-ready")
    m.check(sum((folder / f).stat().st_size for f in ("llama.zip", "model.gguf")) == 2772067299 and not list(folder.glob("*.part")), "every file whole")
    m.click(DELETE_MODEL)
    time.sleep(0.5)
    m.click(DELETE_YES)
    m.check(until(lambda: not folder.exists() or size_of(folder) == 0, 30), "«Видалити» removes it")


def emoji(m: Movo, _tmp: Path):
    folder, files = m.home / "models" / "emotions-small", {"model.onnx": 268449278, "tokenizer.json": 34363286}
    on = lambda: read(m.home / "movo.json").get("emoji")  # noqa: E731
    room = lambda: check_app.memory_mb(m.proc.pid)[1]  # noqa: E731
    m.start()
    m.open()
    m.click(TEXT_PAGE)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "emoji-no-model")
    m.click(TO_MODEL)
    time.sleep(1)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "emoji-model")
    m.click(DOWNLOAD_EMOJI)
    m.check(until(lambda: all((folder / f).is_file() and (folder / f).stat().st_size == n for f, n in files.items()) and (folder / "ready.json").is_file(), 300), "«До моделі», «Завантажити»: the emoji's model is whole")
    time.sleep(3)
    without = room()
    m.menu(14)
    m.check(until(lambda: on() is True, 5), "the menu switches emoji on")
    m.check(until(lambda: room() > without + 200, 20), f"the model is loaded ({without:.0f} MB, then {room():.0f})")
    m.click(TEXT_PAGE)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "emoji-on")
    m.menu(14)
    m.check(until(lambda: on() is False, 5) and until(lambda: room() < without + 60, 20), f"switched off, it leaves the memory ({room():.0f} MB)")
    m.menu(14)
    until(lambda: room() > without + 200, 20)
    m.click(MODELS_PAGE)
    if m.shots and (shot := m.picture()):
        m.keep(shot, "emoji-ready")
    m.click(DELETE_MODEL)
    time.sleep(0.5)
    m.click(DELETE_YES)
    m.check(until(lambda: size_of(folder) == 0, 30) and until(lambda: room() < without + 60, 20), "«Видалити» removes it, from the memory too")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, default=ROOT / "dist" / f"movo-{VERSION}")
    p.add_argument("--only", choices=["records", "calls", "broken", "summary", "model", "auto", "data", "stop", "download", "emoji"])
    p.add_argument("--skip", choices=["calls"])
    p.add_argument("--models", type=Path)
    p.add_argument("--shots", type=Path)
    p.add_argument("--aloud", action="store_true")
    a = p.parse_args()
    global MODELS
    MODELS = a.models and a.models.resolve()
    if not (DIALOG / "them.wav").is_file():
        print("SKIP the walk through the program: samples/dialog/uk-d2 (private) is not in this clone")
        return
    for f in (a.app / "movo.exe", EXAMPLES / "hear.exe", EXAMPLES / "fake_call.exe"):
        if not f.is_file():
            sys.exit(f"{f} is missing (see the top of this file)")
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
    if not a.aloud:
        os.environ["MOVO_PLAY_TO"] = SILENT
    outputs = subprocess.run([str(EXAMPLES / "hear.exe"), "--outputs"], capture_output=True, text=True, encoding="utf-8", timeout=20).stdout
    sound = a.aloud or SILENT in outputs
    for name, part in (("records", records), ("broken", broken), ("calls", calls), ("summary", summary), ("model", model), ("auto", auto), ("data", data), ("stop", data_stop), ("download", download), ("emoji", emoji)):
        if name in ("download", "emoji") and a.only != name:
            continue
        if name == a.skip:
            print(f"SKIP {name}: left out (--skip)", flush=True)
        elif name in ("model", "auto", "download") and not BUILT_IN:
            if a.only == name:
                print(f"SKIP {name}: the program hides the models for summaries")
        elif name in ("model", "auto") and not MODELS:
            if a.only in (None, name):
                print(f"SKIP {name}: no --models")
        elif a.only in (None, name):
            tmp = Path(tempfile.mkdtemp(prefix="movo-live-check-"))
            m = Movo(a.app, tmp, a.shots, sound)
            try:
                part(m, tmp)
            finally:
                # a copy that Movo started itself is ended too
                if m.proc is None or m.proc.poll() is not None:
                    pid = movo_at(m.home / "movo.exe", 0)
                    m.proc = Restarted(pid) if pid else None
                m.quit()
                until(lambda: (shutil.rmtree(tmp, ignore_errors=True), not tmp.exists())[1], 30)
                check_app.check(not tmp.exists(), f"{name}: nothing left behind")
    print("all passed" if not check_app.fails else f"FAILED: {check_app.fails}")
    sys.exit(1 if check_app.fails else 0)


if __name__ == "__main__":
    main()
