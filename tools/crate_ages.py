"""Supply-chain check: every crates.io package in Cargo.lock must be released at least MIN_DAYS days ago.

python -X utf8 tools/crate_ages.py [--lock Cargo.lock] [--days 14] [--fix]

Reads the lockfile, asks the crates.io API for each version's release date (one request per crate, 1 s apart as the
crates.io crawler policy asks), prints the ones younger than the limit and exits 1 if any. Cached answers go to
target/crate-ages.json so a rerun only asks for crates it has not seen.

--fix: for each package that is too new, `cargo update -p <name>@<version> --precise <older>` with the newest
compatible, not yanked version that is old enough (tried newest first), then checks again (a downgrade can pull in
other versions); up to 5 rounds. Changes Cargo.lock only.
"""
import argparse
import datetime as dt
import json
import subprocess
import sys
import time
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / "target" / "crate-ages.json"
AGENT = {"User-Agent": "tinyasr-ptt crate-age check"}


def versions(name: str) -> list[dict]:
    req = urllib.request.Request(f"https://crates.io/api/v1/crates/{name}/versions", headers=AGENT)
    with urllib.request.urlopen(req, timeout=30) as r:
        out = json.load(r)["versions"]
    time.sleep(1)
    return out


def released(name: str, cache: dict) -> dict:
    if name not in cache:
        cache[name] = {v["num"]: v["created_at"][:10] for v in versions(name)}
    return cache[name]


def compatible(a: str, b: str) -> bool:
    """b is in a's semver-compatible range (cargo's caret rule); pre-releases excluded."""
    a, b = a.split("+")[0], b.split("+")[0]  # build metadata ("+spec-1.1.0") is not a pre-release
    if "-" in b:
        return False
    pa = [int(x) for x in a.split("-")[0].split(".")[:3]]
    pb = [int(x) for x in b.split(".")[:3]]
    if pa[0] != pb[0]:
        return False
    return pa[0] != 0 or pa[1] == pb[1]


def check(lock_path: Path, days: int, cache: dict) -> tuple[int, list[str], list[tuple[str, str]]]:
    lock = tomllib.loads(lock_path.read_text(encoding="utf-8"))
    today = dt.date.today()
    young, pairs = [], []
    pkgs = [x for x in lock["package"] if x.get("source", "").startswith("registry+")]
    for x in pkgs:
        day = released(x["name"], cache).get(x["version"])
        if day is None:
            cache.pop(x["name"], None)  # a version newer than the cached list: ask again once
            day = released(x["name"], cache).get(x["version"])
        if day is None:
            young.append(f"{x['name']} {x['version']}: not on crates.io")
        elif (age := (today - dt.date.fromisoformat(day)).days) < days:
            young.append(f"{x['name']} {x['version']}: {day} ({age} days)")
            pairs.append((x["name"], x["version"]))
    return len(pkgs), young, pairs


def fix(pairs: list[tuple[str, str]], days: int, lock_path: Path):
    limit = dt.date.today() - dt.timedelta(days=days)
    for name, ver in pairs:
        cands = [v["num"] for v in versions(name)
                 if not v["yanked"] and dt.date.fromisoformat(v["created_at"][:10]) <= limit and compatible(ver, v["num"])]
        for c in cands:
            r = subprocess.run(["cargo", "update", "--manifest-path", str(lock_path.parent / "Cargo.toml"),
                                "-p", f"{name}@{ver}", "--precise", c], capture_output=True, text=True)
            if r.returncode == 0:
                print(f"fixed {name} {ver} -> {c}", flush=True)
                break
        else:
            print(f"could not fix {name} {ver} (tried {cands[:5]})", flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--lock", type=Path, default=ROOT / "Cargo.lock")
    p.add_argument("--days", type=int, default=14)
    p.add_argument("--fix", action="store_true", help="downgrade too new packages in Cargo.lock")
    a = p.parse_args()
    cache = json.loads(CACHE.read_text(encoding="utf-8")) if CACHE.exists() else {}
    try:
        n, young, pairs = check(a.lock, a.days, cache)
        rounds = 0
        while a.fix and pairs and rounds < 5:
            fix(pairs, a.days, a.lock)
            n, young, pairs = check(a.lock, a.days, cache)
            rounds += 1
    finally:
        CACHE.parent.mkdir(exist_ok=True)
        CACHE.write_text(json.dumps(cache, indent=1), encoding="utf-8", newline="\n")
    print(f"{n} crates checked, limit {a.days} days")
    for y in young:
        print("TOO NEW", y)
    sys.exit(1 if young else 0)


if __name__ == "__main__":
    main()
