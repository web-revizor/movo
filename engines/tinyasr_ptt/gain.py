"""Automatic gain for a quiet microphone: brings speech up to a steady level before recognition.

AutoGain().process(chunk) on 16 kHz float32 chunks, in order. The speech level is the loudest recent chunk (rises at
once, falls slowly), so pauses between words do not pump the gain up; the gain never cuts below 1x and is capped, so
silence is not raised to loud noise. Peaks above LIMIT are squeezed softly instead of clipping. One instance can live
across recordings: it keeps what it learned about the microphone.
"""
import numpy as np

TARGET = 0.08  # RMS of a loud 20 ms chunk after gain (about -22 dBFS)
MAX_GAIN = 32.0  # +30 dB
FLOOR = 0.0005  # chunks quieter than this are noise and do not teach the level
RELEASE_S = 2.0  # the level estimate falls by e over this time without loud chunks
SMOOTH_S = 0.15  # gain changes are spread over this time
LIMIT = 0.8


class AutoGain:
    def __init__(self, rate: int = 16000):
        self.rate = rate
        self.level = 0.0
        self.gain = 1.0

    def process(self, x: np.ndarray) -> np.ndarray:
        if not len(x):
            return x
        dt = len(x) / self.rate
        rms = float(np.sqrt(np.mean(x * x)))
        self.level *= float(np.exp(-dt / RELEASE_S))
        if rms > FLOOR:
            self.level = max(self.level, rms)
        want = min(MAX_GAIN, max(1.0, TARGET / self.level)) if self.level > 0 else self.gain
        k = 1.0 - float(np.exp(-dt / SMOOTH_S))
        g0, self.gain = self.gain, self.gain + (want - self.gain) * k
        y = x * np.linspace(g0, self.gain, len(x), dtype=np.float32)  # no step at chunk edges
        over = np.abs(y) > LIMIT
        if over.any():
            a = np.abs(y[over])
            y[over] = np.sign(y[over]) * (LIMIT + (1 - LIMIT) * np.tanh((a - LIMIT) / (1 - LIMIT)))
        return y.astype(np.float32, copy=False)
