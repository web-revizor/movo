"""Push-to-talk trigger: a mouse button or key, optionally with modifiers, seen through low-level hooks.

A trigger is a "+"-joined string: modifiers (ctrl, alt, shift, win) followed by one main part, "mouse:x1" /
"mouse:x2" / "mouse:middle" or "key:<virtual-key code>". Examples: "mouse:x2", "key:124" (F13),
"ctrl+mouse:x1", "ctrl+alt+key:68" (Ctrl+Alt+D), "ctrl+win" (modifiers only: the last one is the main part).

It fires when the main part goes down while exactly the trigger's modifiers are held, and ends when the main part
goes up. Only the hooks the trigger needs are installed (keyboard for keys and modifiers, mouse for buttons). The main part's own events are swallowed (the button / key does nothing else); modifiers always pass
through. Events Windows marks as injected (our own Ctrl+V paste) are ignored.

learn(): returns the combination the user presses twice in a row (everything held at once, taken when all of it is
released), showing every event it sees.
"""
import ctypes
import ctypes.wintypes as wt
import queue
import threading
import time
from typing import Callable, Optional

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

WH_KEYBOARD_LL, WH_MOUSE_LL = 13, 14
WM_QUIT = 0x0012
WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP = 0x0100, 0x0101, 0x0104, 0x0105
WM_MBUTTONDOWN, WM_MBUTTONUP = 0x0207, 0x0208
WM_XBUTTONDOWN, WM_XBUTTONUP = 0x020B, 0x020C
LLKHF_INJECTED, LLMHF_INJECTED = 0x10, 0x01

MODIFIER_VK = {0x10: "shift", 0xA0: "shift", 0xA1: "shift", 0x11: "ctrl", 0xA2: "ctrl", 0xA3: "ctrl",
               0x12: "alt", 0xA4: "alt", 0xA5: "alt", 0x5B: "win", 0x5C: "win"}
MOD_ORDER = ["ctrl", "alt", "shift", "win"]
# Alone (without a modifier) these would break typing, so learn() does not accept them as a trigger.
TYPING_KEYS = set(range(0x30, 0x5B)) | set(range(0xBA, 0xC1)) | set(range(0xDB, 0xE0)) | {0x08, 0x09, 0x0D, 0x14,
                                                                                            0x1B, 0x20}

KEY_NAMES = {**{0x7C + i: f"F{13 + i}" for i in range(12)}, **{0x70 + i: f"F{1 + i}" for i in range(12)},
             **{0x30 + i: str(i) for i in range(10)}, **{0x41 + i: chr(0x41 + i) for i in range(26)},
             0xAD: "Volume Mute", 0xAE: "Volume Down", 0xAF: "Volume Up", 0xB0: "Next Track", 0xB1: "Prev Track",
             0xB3: "Play/Pause", 0xA6: "Browser Back", 0xA7: "Browser Forward", 0x13: "Pause", 0x91: "Scroll Lock",
             0x2C: "Print Screen", 0x2D: "Insert", 0x2E: "Delete", 0x24: "Home", 0x23: "End", 0x21: "Page Up",
             0x22: "Page Down", 0x20: "Space", 0x0D: "Enter", 0x1B: "Esc", 0x09: "Tab", 0x08: "Backspace"}
MOUSE_NAMES = {"x1": "Mouse X1 (Back)", "x2": "Mouse X2 (Forward)", "middle": "Mouse Middle"}


class KBDLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [("vkCode", wt.DWORD), ("scanCode", wt.DWORD), ("flags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


class MSLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [("pt", wt.POINT), ("mouseData", wt.DWORD), ("flags", wt.DWORD), ("time", wt.DWORD),
                ("dwExtraInfo", ctypes.c_size_t)]


HOOKPROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, wt.WPARAM, wt.LPARAM)
user32.SetWindowsHookExW.argtypes = [ctypes.c_int, HOOKPROC, wt.HINSTANCE, wt.DWORD]
user32.SetWindowsHookExW.restype = wt.HHOOK
user32.CallNextHookEx.argtypes = [wt.HHOOK, ctypes.c_int, wt.WPARAM, wt.LPARAM]
user32.CallNextHookEx.restype = ctypes.c_ssize_t
user32.UnhookWindowsHookEx.argtypes = [wt.HHOOK]
user32.PostThreadMessageW.argtypes = [wt.DWORD, wt.UINT, wt.WPARAM, wt.LPARAM]
kernel32.GetModuleHandleW.restype = wt.HMODULE


def parse(trigger: str) -> tuple:
    """(frozenset of modifiers, main part) of a trigger string."""
    parts = [p.strip().lower() for p in trigger.split("+") if p.strip()]
    if not parts:
        raise ValueError("empty trigger")
    for p in parts:
        if p not in MOD_ORDER and not p.startswith(("key:", "mouse:")):
            raise ValueError(f"bad trigger part {p!r}: use ctrl / alt / shift / win, key:<code> or mouse:x1|x2|middle")
    return frozenset(parts[:-1]), parts[-1]  # modifiers only: the last one is the main part


def describe(trigger: str) -> str:
    mods, main = parse(trigger)
    names = [m.capitalize() for m in MOD_ORDER if m in mods]
    if main.startswith("key:"):
        vk = int(main[4:])
        names.append(KEY_NAMES.get(vk, f"VK 0x{vk:02X}"))
    elif main.startswith("mouse:"):
        names.append(MOUSE_NAMES.get(main[6:], main))
    else:
        names.append(main.capitalize())
    return " + ".join(names)


def _mouse_event(wparam, lparam) -> Optional[tuple]:
    """(part, pressed) for the middle / side buttons, not injected; else None."""
    info = ctypes.cast(lparam, ctypes.POINTER(MSLLHOOKSTRUCT)).contents
    if info.flags & LLMHF_INJECTED:
        return None
    if wparam in (WM_MBUTTONDOWN, WM_MBUTTONUP):
        return "mouse:middle", wparam == WM_MBUTTONDOWN
    if wparam in (WM_XBUTTONDOWN, WM_XBUTTONUP):
        which = (info.mouseData >> 16) & 0xFFFF
        return ("mouse:x1" if which == 1 else "mouse:x2"), wparam == WM_XBUTTONDOWN
    return None


def _key_event(wparam, lparam) -> Optional[tuple]:
    """(part, pressed): a modifier name or "key:<vk>"; not injected."""
    info = ctypes.cast(lparam, ctypes.POINTER(KBDLLHOOKSTRUCT)).contents
    if info.flags & LLKHF_INJECTED or wparam not in (WM_KEYDOWN, WM_SYSKEYDOWN, WM_KEYUP, WM_SYSKEYUP):
        return None
    vk = info.vkCode
    return MODIFIER_VK.get(vk, f"key:{vk}"), wparam in (WM_KEYDOWN, WM_SYSKEYDOWN)


MOUSE_MSGS = {0x0201: "left down", 0x0202: "left up", 0x0204: "right down", 0x0205: "right up",
              0x0207: "middle down", 0x0208: "middle up", 0x020A: "wheel", 0x020E: "wheel tilt"}


def _raw_mouse(wparam, lparam) -> Optional[str]:
    """Readable line for every mouse event except moves (for the learn window)."""
    info = ctypes.cast(lparam, ctypes.POINTER(MSLLHOOKSTRUCT)).contents
    inj = " (injected by software)" if info.flags & LLMHF_INJECTED else ""
    if wparam in (WM_XBUTTONDOWN, WM_XBUTTONUP):
        which = (info.mouseData >> 16) & 0xFFFF
        return f"mouse X{which} {'down' if wparam == WM_XBUTTONDOWN else 'up'}{inj}"
    if wparam in MOUSE_MSGS:
        extra = ""
        if wparam in (0x020A, 0x020E):
            extra = f" {ctypes.c_short((info.mouseData >> 16) & 0xFFFF).value:+d}"
        return f"mouse {MOUSE_MSGS[wparam]}{extra}{inj}"
    return None


def _raw_key(wparam, lparam) -> Optional[str]:
    info = ctypes.cast(lparam, ctypes.POINTER(KBDLLHOOKSTRUCT)).contents
    if wparam not in (WM_KEYDOWN, WM_SYSKEYDOWN, WM_KEYUP, WM_SYSKEYUP):
        return None
    vk = info.vkCode
    name = MODIFIER_VK.get(vk) or KEY_NAMES.get(vk, f"VK 0x{vk:02X}")
    inj = " (injected by software)" if info.flags & LLKHF_INJECTED else ""
    return f"key {name} [vk {vk}, scan {info.scanCode}] {'down' if wparam in (WM_KEYDOWN, WM_SYSKEYDOWN) else 'up'}{inj}"


class _Hooks:
    """Both low-level hooks on one message-loop thread. Tracks held modifiers; handler(part, pressed, mods) returns
    True to swallow the event. monitor(line), if given, gets a readable line for every non-move event."""

    def __init__(self, handler: Callable[[str, bool, frozenset], bool], monitor: Optional[Callable[[str], None]] = None,
                 mouse: bool = True, keyboard: bool = True):
        self.handler = handler
        self.monitor = monitor
        self.want = (mouse, keyboard)
        self.mods: set = set()  # (modifier, vk) of modifier keys held: left and right count apart
        self._tid = None
        self._thread = None
        self._ready = threading.Event()
        self._ok = False
        self._procs = (HOOKPROC(self._on_mouse), HOOKPROC(self._on_key))  # kept alive while hooked

    def held(self) -> frozenset:
        return frozenset(name for name, _vk in self.mods)

    def _call(self, ev, n, wparam, lparam):
        try:
            if ev:
                part, pressed = ev
                before = self.held()
                if part in MOD_ORDER:
                    vk = ctypes.cast(lparam, ctypes.POINTER(KBDLLHOOKSTRUCT)).contents.vkCode
                    (self.mods.add if pressed else self.mods.discard)((part, vk))
                if self.handler(part, pressed, before):
                    return 1
        except Exception as e:  # a hook must never raise into Windows
            print(f"trigger: hook error: {e}")
        return user32.CallNextHookEx(None, n, wparam, lparam)

    def _show(self, raw, n, wparam, lparam):
        if self.monitor and n == 0:
            try:
                line = raw(wparam, lparam)
                if line:
                    self.monitor(line)
            except Exception:
                pass

    def _on_mouse(self, n, wparam, lparam):
        self._show(_raw_mouse, n, wparam, lparam)
        return self._call(_mouse_event(wparam, lparam) if n == 0 else None, n, wparam, lparam)

    def _on_key(self, n, wparam, lparam):
        self._show(_raw_key, n, wparam, lparam)
        return self._call(_key_event(wparam, lparam) if n == 0 else None, n, wparam, lparam)

    def _run(self):
        self._tid = kernel32.GetCurrentThreadId()
        mod = kernel32.GetModuleHandleW(None)
        hm = user32.SetWindowsHookExW(WH_MOUSE_LL, self._procs[0], mod, 0) if self.want[0] else None
        hk = user32.SetWindowsHookExW(WH_KEYBOARD_LL, self._procs[1], mod, 0) if self.want[1] else None
        self._ok = (bool(hm) or not self.want[0]) and (bool(hk) or not self.want[1])
        self._ready.set()
        msg = wt.MSG()
        while self._ok and user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))
        for h in (hm, hk):
            if h:
                user32.UnhookWindowsHookEx(h)

    def start(self) -> bool:
        self._thread = threading.Thread(target=self._run, daemon=True, name="ptt-hooks")
        self._thread.start()
        self._ready.wait(2.0)
        return self._ok

    def stop(self):
        if self._tid and self._thread and self._thread.is_alive():
            user32.PostThreadMessageW(self._tid, WM_QUIT, 0, 0)
            self._thread.join(2.0)


class Trigger:
    """Calls on_press / on_release (each on its own short thread) for the trigger combination."""

    def __init__(self, trigger: str, on_press: Callable[[], None], on_release: Callable[[], None]):
        self.mods, self.main = parse(trigger)
        self.on_press, self.on_release = on_press, on_release
        self.swallow = self.main not in MOD_ORDER
        self._held = False
        # only the hooks this trigger needs: the keyboard one for keys and modifiers, the mouse one for buttons
        self._hooks = _Hooks(self._handle, mouse=self.main.startswith("mouse:"),
                             keyboard=bool(self.mods) or not self.main.startswith("mouse:"))

    def _handle(self, part: str, pressed: bool, mods_before: frozenset) -> bool:
        if part != self.main:
            return False
        if pressed and not self._held:  # key auto-repeat sends more downs: only the first counts
            if mods_before != self.mods:
                return False
            self._held = True
            threading.Thread(target=self.on_press, daemon=True).start()
            return self.swallow
        if pressed:
            return self.swallow
        if self._held:
            self._held = False
            threading.Thread(target=self.on_release, daemon=True).start()
            return self.swallow
        return False

    def start(self) -> bool:
        return self._hooks.start()

    def stop(self):
        self._hooks.stop()


def learn(timeout: Optional[float] = None, confirm: int = 2, show: Optional[Callable[[str], None]] = None) -> Optional[str]:
    """The combination pressed `confirm` times in a row (everything held together, taken when all of it is
    released); None on timeout. show(line), if given, gets every event and every step, printed from this thread."""
    down: list = []  # parts in press order
    peak: list = []
    lines: "queue.Queue[str]" = queue.Queue()
    combos: "queue.Queue[str]" = queue.Queue()

    def handler(part: str, pressed: bool, _mods: frozenset) -> bool:
        if pressed:
            if part not in down:
                down.append(part)
                if len(down) > len(peak):
                    peak[:] = down
        elif part in down:
            down.remove(part)
            if not down and peak:
                mods = [m for m in MOD_ORDER if m in peak]
                mains = [p for p in peak if p not in MOD_ORDER]
                if len(mains) > 1:
                    lines.put(f"   ✗ {len(mains)} buttons / keys at once: use modifiers + one button or key")
                elif mains and not mods and mains[0].startswith("key:") and int(mains[0][4:]) in TYPING_KEYS:
                    lines.put(f"   ✗ {describe(mains[0])} alone would break typing: add a modifier or use another button")
                else:
                    main = mains[0] if mains else next(p for p in reversed(peak) if p in MOD_ORDER)
                    combos.put("+".join([m for m in mods if m != main] + [main]))
                peak.clear()
        # swallow mouse buttons while learning so Back / Forward don't fire
        return part.startswith("mouse:")

    hooks = _Hooks(handler, monitor=(lambda s: lines.put(f"   · {s}")) if show else None)
    if not hooks.start():
        raise RuntimeError(f"could not install input hooks (error {ctypes.get_last_error()})")
    last, count = None, 0
    try:
        t0 = time.time()
        while timeout is None or time.time() - t0 < timeout:
            while show and not lines.empty():
                show(lines.get())
            try:
                c = combos.get(timeout=0.1)
            except queue.Empty:
                continue
            while show and not lines.empty():
                show(lines.get())
            count = count + 1 if c == last else 1
            last = c
            if count >= confirm:
                return c
            if show:
                show(f"→ {describe(c)}  ({count}/{confirm}: press it again to confirm, or press another one)")
    finally:
        hooks.stop()
    return None
