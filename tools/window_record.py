"""Records a promo tour of the settings window as a PNG sequence: the real window, off screen, never active.

python -X utf8 tools/window_record.py --out DIR [--tour settings|records|text|retry|update|whatsnew] [--lang uk|en] [--scale 2]
    [--exe target/release/examples/show.exe]

Build first: cargo build --release -p settings-window --example show (tools/build-low.ps1 on a PC in use).
Runs the example's --record mode (a scripted pointer inside the window, neutral values) at --scale times the size,
and writes into DIR:
  NNNN.png    one per frame (30 fps): the window's picture set into its frame and title bar, grabbed off screen
              by tools/window_shots.py into a temporary folder at the start and enlarged to the same scale;
  cursor.json the pointer per frame in window logical pixels: [{"x", "y", "down"}, ...];
  meta.json   frames, fps, scale, image size, and where the window's client area sits in each image.
DIR is emptied of earlier NNNN.png first. Raw frames go to a temporary folder and are deleted as they are converted.
The window's animations run on the real clock while frames follow a 30 fps timer; when the PC is busy the timer falls
behind, so a run more than --max-late ms behind (default 100) is recorded again, up to --tries times (default 4).
Needs Pillow.
"""
import argparse
import json
import os
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent
BORDER, TITLE = 8, 31  # the frame around the client area in the 100 % screenshots: sides and bottom, top


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("--tour", default="settings", choices=["settings", "records", "text", "retry", "update", "whatsnew"])
    p.add_argument("--lang", default="uk", choices=["uk", "en"])
    p.add_argument("--scale", type=int, default=2)
    p.add_argument("--exe", type=Path, default=ROOT / "target" / "release" / "examples" / "show.exe")
    p.add_argument("--max-late", type=int, default=100)
    p.add_argument("--tries", type=int, default=4)
    a = p.parse_args()
    if not a.exe.exists():
        raise SystemExit(f"missing {a.exe}: cargo build --release -p settings-window --example show")
    frames = Path(tempfile.mkdtemp(prefix="movo-frame-"))
    try:
        # the window's frame and title bar, off screen, as tools/window_shots.py grabs them
        # (the whatsnew tour records the «Що нового» window: its own frame)
        page = "whatsnew-before" if a.tour == "whatsnew" else "button"
        subprocess.run([sys.executable, "-X", "utf8", str(ROOT / "tools" / "window_shots.py"), "--lang", a.lang,
                        "--out", str(frames), "--pages", page, "--exe", str(a.exe)], check=True, stdout=subprocess.DEVNULL)
        shot = frames / a.lang / f"{page}.png"
        k = a.scale
        template = Image.open(shot).convert("RGB")
        # sides and bottom: the screenshot holds the invisible resize area and an edge that comes out black off
        # screen; drop both, the video draws the window's own outline
        template = template.crop((BORDER, 0, template.width - BORDER, template.height - BORDER))
        template = template.resize((template.width * k, template.height * k), Image.LANCZOS)
    finally:
        shutil.rmtree(frames, ignore_errors=True)
    for i in range(1, a.tries + 1):
        late = record(a, template, shot)
        if late <= a.max_late:
            return
        print(f"try {i}: {late} ms behind, more than {a.max_late}" + ("; recording again" if i < a.tries else ""))
    raise SystemExit(f"every try fell more than {a.max_late} ms behind: run it when the PC is less busy")


def record(a, template: Image.Image, shot: Path) -> int:
    """One run into a.out; returns how far (ms) the frame timer fell behind at most."""
    k = a.scale
    cx, cy = 0, TITLE * k
    a.out.mkdir(parents=True, exist_ok=True)
    for f in a.out.glob("[0-9][0-9][0-9][0-9].png"):
        f.unlink()
    tmp = Path(tempfile.mkdtemp(prefix="movo-record-"))
    cmd = [str(a.exe), "--record", str(tmp), "--tour", a.tour] + (["--lang", "en"] if a.lang == "en" else [])
    env = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "SLINT_SCALE_FACTOR": str(k)}
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    n = 0
    size = None
    try:
        end = time.monotonic() + 180
        while time.monotonic() < end:
            raw = tmp / f"{n:04d}.rgba"
            finished = (tmp / "done").exists()
            # a frame is complete once the next one (or the end mark) exists
            if raw.exists() and ((tmp / f"{n + 1:04d}.rgba").exists() or finished):
                data = raw.read_bytes()
                w, h = struct.unpack("<II", data[:8])
                page = Image.frombuffer("RGBA", (w, h), data[8:], "raw", "RGBA", 0, 1).convert("RGB")
                if page.size != (template.width - 2 * cx, template.height - cy - cx):
                    raise SystemExit(f"window {page.size} does not fit the frame from {shot} at scale {k}")
                im = template.copy()
                im.paste(page, (cx, cy))
                im.save(a.out / f"{n:04d}.png", compress_level=1)
                size = im.size
                raw.unlink()
                n += 1
                continue
            if finished and not raw.exists():
                break
            if proc.poll() is not None and not finished:
                raise SystemExit(f"the recording stopped early (exit {proc.returncode})")
            time.sleep(0.01)
        else:
            raise SystemExit("timed out")
        track = json.loads((tmp / "cursor.json").read_text())
        (a.out / "cursor.json").write_text(json.dumps(track))
        meta = {"frames": n, "fps": 30, "scale": k, "width": size[0], "height": size[1], "clientX": cx, "clientY": cy,
                "note": (tmp / "done").read_text().strip()}
        (a.out / "meta.json").write_text(json.dumps(meta, indent=2))
        print(f"{n} frames -> {a.out} ({meta['note']})")
        found = re.search(r"most behind (\d+) ms", meta["note"])
        return int(found.group(1)) if found else 0
    finally:
        if proc.poll() is None:
            proc.kill()
        for f in tmp.glob("*"):
            f.unlink()
        tmp.rmdir()


if __name__ == "__main__":
    main()
