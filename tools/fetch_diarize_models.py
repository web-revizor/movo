"""Downloads the speaker-label (diarization) models from the sherpa-onnx GitHub releases into models/diarize/.

python -X utf8 tools/fetch_diarize_models.py [--emb wespeaker-campp|wespeaker-resnet34|3dspeaker-campp|all]

Always fetches the segmentation model (pyannote segmentation-3.0, unpacked to models/diarize/segmentation.onnx with
its LICENSE). Each embedding model goes to models/diarize/<key>.onnx. Prints size and SHA-256 of each file and writes
models/diarize/SOURCES.md (URL, licence, date). Files already there are not downloaded again.
"""
import argparse
import datetime
import hashlib
import io
import sys
import tarfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "models" / "diarize"
BASE = "https://github.com/k2-fsa/sherpa-onnx/releases/download"
SEG = (f"{BASE}/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2",
       "MIT (pyannote/segmentation-3.0 model card; LICENSE file in the archive)")
EMB = {
    "wespeaker-campp": (f"{BASE}/speaker-recongition-models/wespeaker_en_voxceleb_CAM++.onnx",
                        "CC BY 4.0 (WeSpeaker pretrained models follow their dataset's licence: VoxCeleb)"),
    "wespeaker-resnet34": (f"{BASE}/speaker-recongition-models/wespeaker_en_voxceleb_resnet34_LM.onnx",
                           "CC BY 4.0 (WeSpeaker pretrained models follow their dataset's licence: VoxCeleb)"),
    "3dspeaker-campp": (f"{BASE}/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx",
                        "UNCONFIRMED (3D-Speaker / ModelScope iic): comparison only, not for shipping"),
}


def get(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "movo-dev-tools"})
    with urllib.request.urlopen(req, timeout=120) as r:
        if r.status != 200:
            raise RuntimeError(f"{url}: HTTP {r.status}")
        return r.read()


def note(path: Path) -> str:
    h = hashlib.sha256(path.read_bytes()).hexdigest()
    print(f"{path.name}: {path.stat().st_size / 1e6:.1f} MB sha256 {h}")
    return h


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--emb", default="wespeaker-campp", choices=[*EMB, "all"])
    a = ap.parse_args()
    OUT.mkdir(parents=True, exist_ok=True)
    rows = []
    seg = OUT / "segmentation.onnx"
    if not seg.exists():
        with tarfile.open(fileobj=io.BytesIO(get(SEG[0])), mode="r:bz2") as t:
            for m in t.getmembers():
                name = Path(m.name).name
                if m.isfile() and (name == "model.onnx" or name.upper().startswith("LICENSE")):
                    data = t.extractfile(m).read()
                    (OUT / ("segmentation.onnx" if name == "model.onnx" else "segmentation-LICENSE.txt")).write_bytes(data)
    rows.append(("segmentation.onnx", SEG[0], SEG[1], note(seg)))
    for key in (EMB if a.emb == "all" else [a.emb]):
        url, lic = EMB[key]
        p = OUT / f"{key}.onnx"
        if not p.exists():
            p.write_bytes(get(url))
        rows.append((p.name, url, lic, note(p)))
    old = (OUT / "SOURCES.md").read_text(encoding="utf-8") if (OUT / "SOURCES.md").exists() else ""
    keep = [l for l in old.splitlines()[2:] if l.startswith("|") and not any(f"| {r[0]} |" in l for r in rows)]
    today = datetime.date.today().isoformat()
    lines = ["| File | Source | Licence | SHA-256 | Fetched |", "|---|---|---|---|---|", *keep,
             *[f"| {f} | {u} | {l} | {h} | {today} |" for f, u, l, h in rows]]
    (OUT / "SOURCES.md").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
