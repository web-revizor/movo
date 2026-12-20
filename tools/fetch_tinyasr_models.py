"""Downloads tinyasr's speech model (en-ru-uk.tzf) and paragraph model (tinypar.tpar) into models/.

python -X utf8 tools/fetch_tinyasr_models.py [--out models]

Taken from tinyasr's repository at the commit vendor/README.md names. Each download is checked against its SHA-256 (a
mismatch stops the tool and writes nothing), then unpacked. Files already there are left as they are.
"""
import argparse
import gzip
import hashlib
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COMMIT = "70dc7786290e6481693242ab9f296b6e446576e1"
URL = f"https://raw.githubusercontent.com/dkaraush/tinyasr/{COMMIT}/models/"
SHA256 = {  # of the .gz files
    "en-ru-uk.tzf": "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53",
    "tinypar.tpar": "e8b35212b43fd673de7fd86ced813fe44a2b126132a52b1c394d227e04917f4c",
}


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--out", type=Path, default=ROOT / "models")
    out = p.parse_args().out
    out.mkdir(parents=True, exist_ok=True)
    for name, expected in SHA256.items():
        path = out / name
        if path.is_file():
            print(f"{name}: already there")
            continue
        req = urllib.request.Request(URL + name + ".gz", headers={"User-Agent": "movo-dev-tools"})
        with urllib.request.urlopen(req, timeout=120) as r:
            packed = r.read()
        found = hashlib.sha256(packed).hexdigest()
        if found != expected:
            sys.exit(f"{name}.gz: SHA-256 {found}, expected {expected}")
        part = path.with_name(name + ".part")
        part.write_bytes(gzip.decompress(packed))
        part.replace(path)
        print(f"{name}: {path.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
