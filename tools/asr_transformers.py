"""Recognizes every line of the other side of a test call with a Transformers TDT model (Parakeet), for
tools/asr_compare.py, in the same JSON lines as `cargo run --release -p diarize --example asr_compare`.

<python with torch + transformers> -X utf8 tools/asr_transformers.py <dialog dir> --model <folder>
    [--name parakeet-uk] [--device cuda|cpu] [--dtype float16|float32] > <name>.jsonl

<dialog dir> holds them.wav (16 kHz mono) and truth.tsv (tools/make_dialog.py); every line not by «me» is cut from
them.wav with 0.2 s on each side, as the Rust example does. Prints one JSON object per line:
{"line": i, "start": s, "dur": s, "model": name, "secs": recognition time, "text": ...}; the load time goes to stderr.
The Python needs torch and transformers (AutoModelForTDT); this repository's own .venv has neither.
"""
import argparse
import json
import sys
import time
import wave
from pathlib import Path

import numpy as np

PAD = 0.2


def read_wav(path: Path) -> np.ndarray:
    with wave.open(str(path), "rb") as w:
        if w.getframerate() != 16000 or w.getnchannels() != 1 or w.getsampwidth() != 2:
            sys.exit(f"{path}: needs 16 kHz mono 16-bit")
        return np.frombuffer(w.readframes(w.getnframes()), dtype="<i2").astype(np.float32) / 32768.0


def lines(dialog: Path) -> list[tuple[float, float]]:
    out = []
    for row in (dialog / "truth.tsv").read_text(encoding="utf-8").splitlines():
        f = row.split("\t")
        if len(f) >= 4 and f[2] != "me":
            out.append((float(f[0]), float(f[1])))
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("dialog")
    ap.add_argument("--model", required=True)
    ap.add_argument("--name", default="parakeet-uk")
    ap.add_argument("--device", default="cuda")
    ap.add_argument("--dtype", default="float16")
    a = ap.parse_args()
    import torch
    from transformers import AutoModelForTDT, AutoProcessor

    dialog = Path(a.dialog)
    x = read_wav(dialog / "them.wav")
    cuda = a.device == "cuda" and torch.cuda.is_available()
    dtype = torch.float16 if cuda and a.dtype == "float16" else torch.float32
    t0 = time.perf_counter()
    proc = AutoProcessor.from_pretrained(a.model)
    model = AutoModelForTDT.from_pretrained(a.model, dtype=dtype).to("cuda" if cuda else "cpu").eval()
    print(f"{a.name} loaded in {time.perf_counter() - t0:.2f} s on {'GPU' if cuda else 'CPU'} ({dtype})",
          file=sys.stderr)

    def run(audio: np.ndarray) -> str:
        inputs = proc(audio=[audio], sampling_rate=16000, return_tensors="pt").to(model.device)
        for k, v in inputs.items():
            if torch.is_floating_point(v):
                inputs[k] = v.to(model.dtype)
        with torch.inference_mode():
            out = model.generate(**inputs)
        seq = out.sequences if hasattr(out, "sequences") else out
        return proc.batch_decode(seq, skip_special_tokens=True)[0].strip()

    run(np.zeros(16000, dtype=np.float32))
    for i, (s, d) in enumerate(lines(dialog)):
        a0 = int(max(s - PAD, 0.0) * 16000)
        b = min(int((s + d + PAD) * 16000), len(x))
        t = time.perf_counter()
        text = run(x[min(a0, b):b])
        print(json.dumps({"line": i, "start": round(s, 3), "dur": round(d, 3), "model": a.name,
                          "secs": round(time.perf_counter() - t, 3), "text": text}, ensure_ascii=False), flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
