"""Live recognition of two models on the other side of labelled calls: errors, delay of the words, rewrites, load.

python -X utf8 tools/asr_live.py --online <streaming model dir> --times <offline Parakeet dir> [--tinyasr <model.tzf>]
    [--out dev-docs/results/asr-live] [--threads 4] [--report] [<dialog> ...]

Runs target/release/examples/asr_live.exe (`cargo build --release -p diarize --example asr_live`) once per model and
call (default calls: uk-mixed uk-women uk-d2 uk-d3 uk-d4 uk-d5), each under guarded-run.ps1 at speaking pace, about
10 minutes per model for all six; --report only counts the saved runs again. Writes <out>/<dialog>-<model>.jsonl and
<out>/summary.md.

- WER: final text against truth.tsv, lower-case without punctuation (as tools/asr_compare.py).
- delay: from the end of a word (by the offline model's timestamps) to the moment it is first shown / shown for good;
  only words every model and the offline one got right are counted, so all models are timed on the same words.
- rewrites: shown words that a later text changed, per 100 final words; a word still growing at the end of the text is
  not a rewrite.
- load: seconds of recognizing and of processor time per second of speech, peak memory.
"""
import argparse
import difflib
import json
import re
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from asr_compare import edits  # noqa: E402
from check_record import words  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "target" / "release" / "examples" / "asr_live.exe"
GUARD = Path.home() / ".claude" / "tools" / "sandbox-run" / "guarded-run.ps1"
CALLS = ["uk-mixed", "uk-women", "uk-d2", "uk-d3", "uk-d4", "uk-d5"]


def run(dialog: str, name: str, option: str, model: str, threads: int, out: Path) -> None:
    cmd = [str(EXE), str(ROOT / "samples" / "dialog" / dialog), option, model, "--threads", str(threads)]
    t = time.time()
    # the wrapper reports the process tree's processor time on its last line
    code = ("import subprocess,sys,ctypes as c\n"
            "p=subprocess.Popen(sys.argv[1:]);r=p.wait();v=[c.c_ulonglong() for _ in range(4)]\n"
            "c.windll.kernel32.GetProcessTimes(c.c_void_p(int(p._handle)),*map(c.byref,v))\n"
            "print('cpu=%.2f'%((v[2].value+v[3].value)/1e7),flush=True);sys.exit(r)")
    r = subprocess.run(["pwsh", "-NoProfile", "-File", str(GUARD), "-MemMB", "4096", "-TimeSec", "400", "--",
                        sys.executable, "-X", "utf8", "-c", code, *cmd], capture_output=True, text=True, encoding="utf-8")
    lines = [ln for ln in r.stdout.splitlines() if ln.startswith("{")]
    if r.returncode or not lines:
        sys.exit(f"{dialog} {name}: exit {r.returncode}\n{(r.stdout + r.stderr)[-800:]}")
    cpu = float(re.search(r"cpu=([\d.]+)", r.stdout).group(1))
    peak = int(re.search(r"mem_peak_mb=(\d+)", r.stdout + r.stderr).group(1))
    head = json.dumps({"cpu": cpu, "peak_mb": peak, "seconds": round(time.time() - t, 1)})
    with open(out / f"{dialog}-{name}.jsonl", "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join([head, *lines]) + "\n")
    print(f"{dialog} {name}: {head}", flush=True)


def load(out: Path, dialog: str, name: str) -> tuple[dict, dict[int, dict]]:
    head, *rows = [json.loads(ln) for ln in (out / f"{dialog}-{name}.jsonl").read_text(encoding="utf-8").splitlines()]
    return head, {r["line"]: r for r in rows}


def same(a: list[str], b: list[str]) -> dict[int, int]:
    """Index in a -> index in b of the words the two texts share."""
    return {i + n: j + n for i, j, size in difflib.SequenceMatcher(None, a, b, False).get_matching_blocks()
            for n in range(size)}


def first_and_last(shown: list, final: list[str]) -> list[tuple[float, float]]:
    """For each final word: when it was first shown, and since when it has stayed."""
    first, stay = [None] * len(final), [None] * len(final)
    for t, text in shown:
        here = set(same(final, words(text)))
        for i in range(len(final)):
            if i in here:
                first[i] = t if first[i] is None else first[i]
                stay[i] = t if stay[i] is None else stay[i]
            else:
                stay[i] = None
    return list(zip(first, stay))


def rewrites(shown: list) -> int:
    n = 0
    for (_, a), (_, b) in zip(shown, shown[1:]):
        a, b = words(a), words(b)
        for i, w in enumerate(a):
            new = b[i] if i < len(b) else None
            if new != w and not (i == len(a) - 1 and new and new.startswith(w)):
                n += 1
    return n


def report(out: Path, calls: list[str], names: list[str]) -> str:
    total = {n: {"err": 0, "ref": 0, "busy": 0.0, "dur": 0.0, "cpu": 0.0, "peak": 0, "re": 0, "fin": 0, "wait": [],
                 "first": [], "stay": []} for n in names}
    rows = []
    for d in calls:
        truth = [ln.split("\t") for ln in (ROOT / "samples" / "dialog" / d / "truth.tsv").read_text(encoding="utf-8").splitlines()]
        truth = [words(f[3]) for f in truth if len(f) >= 4 and f[2] != "me"]
        times = load(out, d, "times")[1]
        runs = {n: load(out, d, n) for n in names}
        wer = []
        for n, (head, lines) in runs.items():
            t = total[n]
            e = sum(edits(ref, words(lines[i]["text"])) for i, ref in enumerate(truth))
            size = sum(map(len, truth))
            wer.append(f"{e / size:.3f}")
            t["err"], t["ref"], t["cpu"], t["peak"] = t["err"] + e, t["ref"] + size, t["cpu"] + head["cpu"], max(t["peak"], head["peak_mb"])
            for r in lines.values():
                t["busy"], t["dur"] = t["busy"] + r["busy"], t["dur"] + r["dur"]
                t["re"], t["fin"] = t["re"] + rewrites(r["shown"]), t["fin"] + len(words(r["text"]))
                t["wait"].append(r["wait"])
        rows.append(f"| {d} | " + " | ".join(wer) + " |")
        for i, ref in enumerate(truth):
            said = [(s, w[0]) for s, t in times[i]["words"] if (w := words(t))]
            ends = same(ref, [w for _, w in said])
            found, when = {}, {}
            for n, (_, lines) in runs.items():
                final = words(lines[i]["text"])
                found[n], when[n] = same(ref, final), first_and_last(lines[i]["shown"], final)
            for k, j in ends.items():
                if all(k in found[n] for n in names):
                    for n in names:
                        a, b = when[n][found[n][k]]
                        total[n]["first"].append(a - said[j][0])
                        total[n]["stay"].append(b - said[j][0])
    md = ["| call | " + " | ".join(names) + " |", "|---" * (len(names) + 1) + "|", *rows, "",
          "| all calls | " + " | ".join(names) + " |", "|---" * (len(names) + 1) + "|"]

    def row(title, value):
        md.append(f"| {title} | " + " | ".join(value(total[n]) for n in names) + " |")

    def spread(v):
        return f"{statistics.median(v):.2f} / {statistics.quantiles(v, n=10)[8]:.2f}"

    row("WER", lambda t: f"{t['err'] / t['ref']:.3f}")
    row("word first shown after it was said, s (median / 90 %)", lambda t: spread(t["first"]))
    row("word shown for good, s (median / 90 %)", lambda t: spread(t["stay"]))
    row("rewritten words per 100", lambda t: f"{100 * t['re'] / t['fin']:.0f}")
    row("final text after the last sound, s (median / 90 %)", lambda t: spread(t["wait"]))
    row("recognizing, s per s of speech", lambda t: f"{t['busy'] / t['dur']:.2f}")
    row("processor time, s per s of speech", lambda t: f"{t['cpu'] / t['dur']:.2f}")
    row("peak memory, MB", lambda t: str(t["peak"]))
    t = total[names[0]]
    md.append(f"\n{t['ref']} words, {t['dur']:.0f} s of speech; delays over {len(t['first'])} words all models got right.")
    return "\n".join(md) + "\n"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("dialogs", nargs="*", default=CALLS)
    p.add_argument("--tinyasr", default=str(ROOT / "models" / "en-ru-uk.tzf"))
    p.add_argument("--online")
    p.add_argument("--times")
    p.add_argument("--threads", type=int, default=4)
    p.add_argument("--out", type=Path, default=ROOT / "dev-docs" / "results" / "asr-live")
    p.add_argument("--report", action="store_true")
    a = p.parse_args()
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    calls = a.dialogs or CALLS
    if not a.report:
        if not a.online or not a.times:
            p.error("--online and --times are needed to run the models")
        for d in calls:
            for name, option, model in (("times", "--times", a.times), ("tinyasr", "--tinyasr", a.tinyasr),
                                        ("online", "--online", a.online)):
                run(d, name, option, model, a.threads, out)
    md = report(out, calls, ["tinyasr", "online"])
    with open(out / "summary.md", "w", encoding="utf-8", newline="\n") as f:
        f.write(md)
    print(md)


if __name__ == "__main__":
    main()
