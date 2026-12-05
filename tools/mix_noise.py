"""Makes noisy copies of a 16 kHz mono WAV for VAD / recognition comparisons (tools/compare_wav.py).

.venv/Scripts/python.exe -X utf8 tools/mix_noise.py <in.wav> --snr 10 [--snr 0] [--lead 3] [--seed 1]
.venv/Scripts/python.exe -X utf8 tools/mix_noise.py <in.wav> --beep off --beep 0 --beep -20

For each --snr writes <in>-pink<snr>.wav next to the input: pink noise at that signal-to-noise ratio (speech power
measured over the loudest 50 % of 20 ms frames, so pauses do not lower it). --lead S also prepends S seconds of the
same noise without speech (a press before speaking). The noise is fixed by --seed, so reruns give the same files.

--beep DB writes <in>-beep<DB>.wav: the start beep of the dictation ("Звук запису": 880 Hz, 60 ms, hard edges as
winsound.Beep) heard by the microphone at DB relative to the speech level, as a press lays it out: 0.5 s pre-roll, the
beep, 0.3 s until the speech starts. --beep off writes the same layout without the beep (the control file).
"""
import argparse
import wave
from pathlib import Path

import numpy as np

SR = 16000


def read(path: Path) -> np.ndarray:
    with wave.open(str(path)) as w:
        if (w.getnchannels(), w.getsampwidth(), w.getframerate()) != (1, 2, SR):
            raise SystemExit(f"{path}: need 16 kHz mono 16-bit")
        return np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float64) / 32768


def write(path: Path, x: np.ndarray):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes((np.clip(x, -1, 1 - 1 / 32768) * 32768).astype(np.int16).tobytes())


def pink(n: int, rng: np.random.Generator) -> np.ndarray:
    spec = np.fft.rfft(rng.standard_normal(n))
    f = np.fft.rfftfreq(n)
    f[0] = f[1]
    x = np.fft.irfft(spec / np.sqrt(f), n)
    return x / np.sqrt(np.mean(x ** 2))


def speech_power(x: np.ndarray) -> float:
    frames = x[: len(x) // 320 * 320].reshape(-1, 320)
    p = np.sort(np.mean(frames ** 2, axis=1))
    return float(np.mean(p[len(p) // 2:]))


def beeps(path: Path, x: np.ndarray, levels: list[str]):
    pre, gap, dur = int(0.5 * SR), int(0.3 * SR), int(0.06 * SR)
    tone = np.sin(2 * np.pi * 880 * np.arange(dur) / SR)
    speech_rms = np.sqrt(speech_power(x))
    for lv in levels:
        b = np.zeros(pre + dur + gap)
        if lv != "off":
            b[pre:pre + dur] = tone * np.sqrt(2) * speech_rms * 10 ** (float(lv) / 20)
        out = path.with_name(f"{path.stem}-beep{lv}.wav")
        write(out, np.concatenate([b, x]))
        print(out)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("wav", type=Path)
    p.add_argument("--snr", type=float, action="append", default=[])
    p.add_argument("--beep", action="append", default=[], help="beep level in dB relative to speech, or off")
    p.add_argument("--lead", type=float, default=0.0)
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args()
    x = read(a.wav)
    if a.beep:
        beeps(a.wav, x, a.beep)
    lead = int(a.lead * SR)
    x = np.concatenate([np.zeros(lead), x])
    for snr in a.snr:
        n = pink(len(x), np.random.default_rng(a.seed)) * np.sqrt(speech_power(x[lead:]) / 10 ** (snr / 10))
        suffix = f"-pink{snr:g}" + (f"-lead{a.lead:g}" if lead else "")
        out = a.wav.with_name(a.wav.stem + suffix + ".wav")
        write(out, x + n)
        print(out)


if __name__ == "__main__":
    main()
