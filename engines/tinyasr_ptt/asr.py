"""tinyasr live sessions with TEN VAD through tinyasr.dll (engines/tinyasr-dll: its own ptt_* C API) via ctypes."""
import ctypes
from pathlib import Path

import numpy as np


class Models:
    def __init__(self, dll: Path, model: Path, threads: int):
        self.lib = lib = ctypes.CDLL(str(dll))
        lib.ptt_load.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_uint32, ctypes.c_char_p, ctypes.c_size_t]
        lib.ptt_load.restype = ctypes.c_void_p
        lib.ptt_free.argtypes = [ctypes.c_void_p]
        lib.ptt_session_new.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_uint32]
        lib.ptt_session_new.restype = ctypes.c_void_p
        lib.ptt_session_push.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_float), ctypes.c_size_t]
        lib.ptt_session_push.restype = ctypes.c_char_p
        lib.ptt_session_committed.argtypes = [ctypes.c_void_p]
        lib.ptt_session_committed.restype = ctypes.c_size_t
        lib.ptt_session_finish.argtypes = [ctypes.c_void_p]
        lib.ptt_session_finish.restype = ctypes.c_char_p
        lib.ptt_session_free.argtypes = [ctypes.c_void_p]
        asr = Path(model).read_bytes()
        err = ctypes.create_string_buffer(256)
        self.ptr = lib.ptt_load(asr, len(asr), threads, err, len(err))
        if not self.ptr:
            raise RuntimeError(f"ptt_load: {err.value.decode(errors='replace')}")

    def session(self, lang: str, beam: int) -> "Session":
        return Session(self, lang, beam)


class Session:
    """Feed 16 kHz float32 audio with push(); current() is everything heard so far, finish() the final text.
    lang: "uk", or several ("uk,ru"): each re-decode runs in each and keeps the surest; starts in the first."""

    def __init__(self, m: Models, lang: str, beam: int):
        self.m = m
        self.ptr = m.lib.ptt_session_new(m.ptr, lang.encode(), beam)
        if not self.ptr:
            raise RuntimeError("ptt_session_new failed (TEN VAD did not start?)")
        self.text = ""
        self.sure = ""  # leading part of text: final words and the full-context re-decode of the open sentence

    def push(self, pcm: np.ndarray):
        x = np.ascontiguousarray(pcm, dtype=np.float32)
        r = self.m.lib.ptt_session_push(self.ptr, x.ctypes.data_as(ctypes.POINTER(ctypes.c_float)), len(x))
        if r is not None:
            self.text = r.decode("utf-8", errors="replace")
            n = self.m.lib.ptt_session_committed(self.ptr)
            self.sure = r[:n].decode("utf-8", errors="replace")

    def current(self) -> str:
        return self.text

    def parts(self) -> tuple[str, str]:
        """(sure, draft): the text heard so far; draft is the newest words from the streaming pass only."""
        return self.sure, self.text[len(self.sure):]

    def finish(self) -> str:
        r = self.m.lib.ptt_session_finish(self.ptr)
        if r is not None:
            self.text = r.decode("utf-8", errors="replace")
        return self.text

    def close(self):
        if self.ptr:
            self.m.lib.ptt_session_free(self.ptr)
            self.ptr = None
