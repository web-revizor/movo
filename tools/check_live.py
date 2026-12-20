"""Walks through the built program as a person does: the window's buttons pressed, names typed, the player heard, an
agent's commands given, calls noticed and recorded. What each step must do is read from the files and the sound.

python -X utf8 tools/check_live.py [--app dist/movo-<version>] [--only records|broken|calls] [--shots <folder>]
  [--aloud]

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
import time
import wave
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
k.OpenThread.restype = wt.HANDLE
k.SuspendThread.argtypes = k.ResumeThread.argtypes = k.CloseHandle.argtypes = [wt.HANDLE]

# places in the window, pixels at 100 %
RECORDS, PEOPLE, AGENTS, SWAPS = (70, 56), (70, 91), (70, 126), (70, 259)
FIRST_RECORD = (310, 150)
AGAIN, AGAIN_START = (725, 62), (706, 146)
SECOND_CHANGE_OLD, SAVE_CHOSEN = (562, 353), (880, 562)
FIRST_SPEAKER, ADD_PERSON = (505, 134), (570, 210)
SEARCH = (300, 71)
LINE_20S, PLAY, FORWARD_10, SPEED = (770, 344), (697, 560), (738, 560), (905, 560)
FIRST_PERSON, WORK_OF_PERSON = (300, 113), (501, 146)
ACCESS, WORK_READ_NAME = (898, 81), (858, 192)
ADD_SWAP = (884, 25)
OFFER_YES = (262, 75)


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
            from rgba_to_png import png
            w, h, bgra = shot
            rgba = bytearray(bgra)
            rgba[0::4], rgba[2::4] = bgra[2::4], bgra[0::4]
            rgba[3::4] = b"\xff" * (w * h)
            self.shots.mkdir(parents=True, exist_ok=True)
            (self.shots / f"{len(check_app.fails)}.png").write_bytes(png(w, h, bytes(rgba)))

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


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, default=ROOT / "dist" / f"movo-{VERSION}")
    p.add_argument("--only", choices=["records", "calls", "broken"])
    p.add_argument("--shots", type=Path)
    p.add_argument("--aloud", action="store_true")
    a = p.parse_args()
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
    for name, part in (("records", records), ("broken", broken), ("calls", calls)):
        if a.only in (None, name):
            tmp = Path(tempfile.mkdtemp(prefix="movo-live-check-"))
            m = Movo(a.app, tmp, a.shots, sound)
            try:
                part(m, tmp)
            finally:
                m.quit()
                until(lambda: (shutil.rmtree(tmp, ignore_errors=True), not tmp.exists())[1], 30)
                check_app.check(not tmp.exists(), f"{name}: nothing left behind")
    print("all passed" if not check_app.fails else f"FAILED: {check_app.fails}")
    sys.exit(1 if check_app.fails else 0)


if __name__ == "__main__":
    main()
