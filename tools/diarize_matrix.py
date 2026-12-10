"""Speaker-label quality matrix: embedding model × clustering threshold × test file → DER, speakers, time, memory.

python -X utf8 tools/diarize_matrix.py [--emb wespeaker-campp,wespeaker-resnet34,3dspeaker-campp]
    [--thresholds 0.3,0.4,0.5,0.6,0.7] [--threads 4] [--known] [--min-on 0.3] [--min-off 0.5]
    [--dialogs uk-mixed,uk-women] [--no-vox] [--out results.md]

Runs target/release/examples/diarize.exe (build: cargo build --release -p diarize --example diarize) under
guarded-run (2 GB, 300 s each) at below-normal priority on the «Вони» streams of the --dialogs folders in
samples/dialog (reference truth.rttm without «me»; the gate's set uk-mixed and uk-women by default) and, unless
--no-vox, on the VoxConverse files in samples/datasets/voxconverse. Scores with
check_diarize (collar 0.25 s). Prints a Markdown table per model and the mean DER per (model, threshold); --out
writes the same. --known gives the diarizer each file's true number of speakers (as «Обробити ще раз» does with the
count the user picks). --min-on / --min-off: shortest kept turn and shortest pause inside one voice (the app's
0.3 / 0.5 by default); comma lists run every pair. RTTM outputs go to a temporary folder.
"""
import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_diarize import der, read_rttm  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "examples" / "diarize.exe"
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
MODELS = ROOT / "models" / "diarize"


def cases(dialogs: list[str], vox: bool) -> list[tuple[str, Path, Path, bool]]:
    out = []
    for name in dialogs:
        d = ROOT / "samples" / "dialog" / name
        out.append((name, d / "them.wav", d / "truth.rttm", True))
    if vox:
        for w in sorted((ROOT / "samples" / "datasets" / "voxconverse").glob("*.wav")):
            out.append((f"vox-{w.stem}", w, w.with_suffix(".rttm"), False))
    return out


def run(wav: Path, emb: str, threshold: float, threads: int, out: Path, speakers: int = 0,
        min_on: float = 0.3, min_off: float = 0.5) -> tuple[float, int]:
    cmd = ["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", "2048", "-TimeSec", "300", "--",
           str(EXE), str(wav), "--seg", str(MODELS / "segmentation.onnx"), "--emb", str(MODELS / f"{emb}.onnx"),
           "--threshold", str(threshold), "--threads", str(threads), "--speakers", str(speakers),
           "--min-on", str(min_on), "--min-off", str(min_off)]
    p = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace",
                       creationflags=subprocess.BELOW_NORMAL_PRIORITY_CLASS)
    if p.returncode != 0:
        raise RuntimeError(f"{wav.name} {emb} {threshold}: exit {p.returncode}\n{p.stderr[-800:]}")
    out.write_text(p.stdout, encoding="utf-8")
    secs = re.search(r"in ([\d.]+) s", p.stderr)
    mem = re.search(r"mem_peak_mb=(\d+)", p.stderr)
    return (float(secs.group(1)) if secs else -1.0, int(mem.group(1)) if mem else -1)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--emb", default="wespeaker-campp,wespeaker-resnet34,3dspeaker-campp")
    ap.add_argument("--thresholds", default="0.3,0.4,0.5,0.6,0.7")
    ap.add_argument("--threads", type=int, default=4)
    ap.add_argument("--known", action="store_true")
    ap.add_argument("--min-on", default="0.3")
    ap.add_argument("--min-off", default="0.5")
    ap.add_argument("--dialogs", default="uk-mixed,uk-women")
    ap.add_argument("--no-vox", action="store_true")
    ap.add_argument("--out")
    a = ap.parse_args()
    files = cases([d for d in a.dialogs.split(",") if d], not a.no_vox)
    if not files:
        print("no test files: give --dialogs or drop --no-vox", file=sys.stderr)
        return 1
    if not EXE.exists():
        print(f"{EXE} missing: cargo build --release -p diarize --example diarize", file=sys.stderr)
        return 1
    embs = [e for e in a.emb.split(",") if e]
    ths = [float(t) for t in a.thresholds.split(",")]
    turns = [(float(on), float(off)) for on in a.min_on.split(",") for off in a.min_off.split(",")]
    lines, mean = [], {}
    with tempfile.TemporaryDirectory() as tmp:
        for emb in embs:
            lines += [f"\n### {emb}\n", "| file | threshold | min on / off | DER | missed | false alarm | confusion | "
                      "speakers found / true | s | MB |", "|---|---|---|---|---|---|---|---|---|---|"]
            for on, off in turns:
                for th in ths:
                    ders = []
                    for name, wav, ref_path, drop_me in files:
                        hyp_path = Path(tmp) / f"{name}-{emb}-{th}-{on}-{off}.rttm"
                        ref = [t for t in read_rttm(str(ref_path)) if not (drop_me and t[2] == "me")]
                        known = len({t[2] for t in ref}) if a.known else 0
                        secs, mb = run(wav, emb, th, a.threads, hyp_path, known, on, off)
                        r = der(ref, read_rttm(str(hyp_path)), 0.25)
                        ders.append(r["der"])
                        lines.append(f"| {name} | {th} | {on} / {off} | {r['der']:.3f} | {r['missed']:.3f} | "
                                     f"{r['false_alarm']:.3f} | {r['confusion']:.3f} | {r['speakers_hyp']} / "
                                     f"{r['speakers_ref']} | {secs:.1f} | {mb} |")
                        print(lines[-1], flush=True)
                    mean[(emb, on, off, th)] = sum(ders) / len(ders)
    lines += ["\n### Mean DER over all files\n", "| model | min on / off | " + " | ".join(str(t) for t in ths) + " |",
              "|---|---|" + "---|" * len(ths)]
    for emb in embs:
        for on, off in turns:
            lines.append(f"| {emb} | {on} / {off} | " + " | ".join(f"{mean[(emb, on, off, t)]:.3f}" for t in ths) + " |")
    best = min(mean, key=mean.get)
    lines.append(f"\nBest: {best[0]} at threshold {best[3]}, min on / off {best[1]} / {best[2]} "
                 f"(mean DER {mean[best]:.3f})")
    text = "\n".join(lines) + "\n"
    print(text)
    if a.out:
        Path(a.out).write_text(text, encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
