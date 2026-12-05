"""Supply-chain check: every crates.io package in Cargo.lock must be released at least MIN_DAYS days ago.

python -X utf8 tools/crate_ages.py [--lock Cargo.lock] [--days 14]

Reads the lockfile, asks the crates.io API for each version's release date (one request per crate, 1 s apart as the
crates.io crawler policy asks), prints the ones younger than the limit and exits 1 if any. Cached answers go to
target/crate-ages.json so a rerun only asks for crates it has not seen.
"""
import argparse
import datetime as dt
import json
import sys
import time
import tomllib
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CACHE = ROOT / "target" / "crate-ages.json"


def released(name: str, cache: dict) -> dict:
    if name not in cache:
        req = urllib.request.Request(f"https://crates.io/api/v1/crates/{name}/versions",
                                     headers={"User-Agent": "tinyasr-ptt crate-age check"})
        with urllib.request.urlopen(req, timeout=30) as r:
            cache[name] = {v["num"]: v["created_at"][:10] for v in json.load(r)["versions"]}
        time.sleep(1)
    return cache[name]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--lock", type=Path, default=ROOT / "Cargo.lock")
    p.add_argument("--days", type=int, default=14)
    a = p.parse_args()
    lock = tomllib.loads(a.lock.read_text(encoding="utf-8"))
    cache = json.loads(CACHE.read_text(encoding="utf-8")) if CACHE.exists() else {}
    today = dt.date.today()
    young = []
    pkgs = [x for x in lock["package"] if x.get("source", "").startswith("registry+")]
    try:
        for x in pkgs:
            day = released(x["name"], cache).get(x["version"])
            if day is None:
                young.append(f"{x['name']} {x['version']}: not on crates.io")
            elif (age := (today - dt.date.fromisoformat(day)).days) < a.days:
                young.append(f"{x['name']} {x['version']}: {day} ({age} days)")
    finally:
        CACHE.parent.mkdir(exist_ok=True)
        CACHE.write_text(json.dumps(cache, indent=1), encoding="utf-8", newline="\n")
    print(f"{len(pkgs)} crates checked, limit {a.days} days")
    for y in young:
        print("TOO NEW", y)
    sys.exit(1 if young else 0)


if __name__ == "__main__":
    main()
