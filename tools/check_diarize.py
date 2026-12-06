"""Scores speaker labels (diarization) against a reference: DER and the number of speakers.

python -X utf8 tools/check_diarize.py <ref.rttm> <hyp.rttm> [--collar 0.25] [--streams them] [--json]
python -X utf8 tools/check_diarize.py --self-test

RTTM lines: SPEAKER <file> 1 <start> <duration> <NA> <NA> <speaker> <NA> <NA>. Scored on 10 ms frames; time within
±collar of every reference turn boundary is not scored. DER = (missed + false alarm + confusion) / reference speech,
each counted per speaker per frame (overlaps count twice); hypothesis speakers are mapped to reference ones by the
mapping with the most shared time (all permutations up to 7 speakers, greedy above). --streams them drops the
reference's «me» rows (the microphone stream is not diarized).
"""
import argparse
import itertools
import json
import sys

STEP = 0.01


def read_rttm(path: str) -> list[tuple[float, float, str]]:
    out = []
    for line in open(path, encoding="utf-8"):
        p = line.split()
        if len(p) >= 8 and p[0] == "SPEAKER":
            start, dur = float(p[3]), float(p[4])
            out.append((start, start + dur, p[7]))
    return out


def frames(turns, n: int) -> list[set]:
    out = [set() for _ in range(n)]
    for s, e, k in turns:
        for f in range(int(round(s / STEP)), min(n, int(round(e / STEP)))):
            out[f].add(k)
    return out


def best_map(overlap: dict, hyp_spk: list, ref_spk: list) -> dict:
    if len(hyp_spk) <= 7 and len(ref_spk) <= 7:
        best, best_sum = {}, -1
        pad = ref_spk + [None] * max(0, len(hyp_spk) - len(ref_spk))
        for perm in itertools.permutations(pad, len(hyp_spk)):
            total = sum(overlap.get((h, r), 0) for h, r in zip(hyp_spk, perm) if r is not None)
            if total > best_sum:
                best, best_sum = {h: r for h, r in zip(hyp_spk, perm) if r is not None}, total
        return best
    m, used = {}, set()
    for (h, r), _ in sorted(overlap.items(), key=lambda x: -x[1]):
        if h not in m and r not in used:
            m[h] = r
            used.add(r)
    return m


def der(ref, hyp, collar: float = 0.25) -> dict:
    end = max([e for _, e, _ in ref + hyp] + [0.0])
    n = int(round(end / STEP)) + 1
    rf, hf = frames(ref, n), frames(hyp, n)
    scored = [True] * n
    c = int(round(collar / STEP))
    for s, e, _ in ref:
        for b in (int(round(s / STEP)), int(round(e / STEP))):
            for f in range(max(0, b - c), min(n, b + c)):
                scored[f] = False
    overlap: dict = {}
    for f in range(n):
        if scored[f]:
            for h in hf[f]:
                for r in rf[f]:
                    overlap[(h, r)] = overlap.get((h, r), 0) + 1
    ref_spk = sorted({k for _, _, k in ref})
    hyp_spk = sorted({k for _, _, k in hyp})
    m = best_map(overlap, hyp_spk, ref_spk)
    total = missed = fa = conf = 0
    for f in range(n):
        if not scored[f]:
            continue
        nr, nh = len(rf[f]), len(hf[f])
        correct = len({m.get(h) for h in hf[f]} & rf[f])
        total += nr
        missed += max(0, nr - nh)
        fa += max(0, nh - nr)
        conf += min(nr, nh) - correct
    t = max(total, 1)
    return {"der": (missed + fa + conf) / t, "missed": missed / t, "false_alarm": fa / t, "confusion": conf / t,
            "speakers_ref": len(ref_spk), "speakers_hyp": len(hyp_spk)}


def self_test():
    a = [(0.0, 10.0, "A"), (10.0, 20.0, "B"), (20.0, 30.0, "A"), (30.0, 40.0, "B")]
    r = der(a, a, 0.0)
    assert r["der"] == 0, r
    renamed = [(s, e, {"A": "x", "B": "y"}[k]) for s, e, k in a]
    r = der(a, renamed, 0.0)
    assert r["der"] == 0 and r["speakers_hyp"] == 2, r
    r = der(a, [], 0.0)
    assert abs(r["der"] - 1.0) < 1e-9 and abs(r["missed"] - 1.0) < 1e-9, r
    wrong = [(0.0, 10.0, "B")] + a[1:]
    r = der(a, wrong, 0.0)
    assert abs(r["confusion"] - 0.25) < 1e-6 and abs(r["der"] - 0.25) < 1e-6, r
    print("self-test ok")


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("ref", nargs="?")
    ap.add_argument("hyp", nargs="?")
    ap.add_argument("--collar", type=float, default=0.25)
    ap.add_argument("--streams", choices=["all", "them"], default="all")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()
    if a.self_test:
        self_test()
        return 0
    if not (a.ref and a.hyp):
        ap.error("ref and hyp are needed")
    ref = read_rttm(a.ref)
    if a.streams == "them":
        ref = [t for t in ref if t[2] != "me"]
    r = der(ref, read_rttm(a.hyp), a.collar)
    if a.json:
        print(json.dumps(r))
    else:
        print(f"DER={r['der']:.3f} missed={r['missed']:.3f} false_alarm={r['false_alarm']:.3f} "
              f"confusion={r['confusion']:.3f} speakers ref={r['speakers_ref']} hyp={r['speakers_hyp']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
