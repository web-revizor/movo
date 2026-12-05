"""The microphone stream: open all the time (keeps the moment before the press for the recording, Windows shows the
microphone as in use) or only while recording (the first ~50 ms after the press, ~230 ms after a long pause, can be
lost).

m = Mic(open_stream, only_recording=False); m.sync(recording=False) ... m.sync(recording=True) ... m.close()
open_stream() returns a started stream with stop() and close(). sync() opens or closes it as the mode and the
recording state want; call it whenever either changes. Thread-safe.
"""
import threading
from typing import Callable, Protocol


class Stream(Protocol):
    def stop(self) -> None: ...
    def close(self) -> None: ...


class Mic:
    def __init__(self, open_stream: Callable[[], Stream], only_recording: bool):
        self._open = open_stream
        self.only_recording = only_recording
        self._stream: Stream | None = None
        self._lock = threading.Lock()

    @property
    def is_open(self) -> bool:
        return self._stream is not None

    def sync(self, recording: bool):
        want = recording or not self.only_recording
        with self._lock:
            if want and self._stream is None:
                self._stream = self._open()
            elif not want and self._stream is not None:
                self._shut()

    def close(self):
        with self._lock:
            if self._stream is not None:
                self._shut()

    def _shut(self):
        s, self._stream = self._stream, None
        s.stop()
        s.close()
