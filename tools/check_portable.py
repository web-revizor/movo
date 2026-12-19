"""Checks the portable build as it will be used: the newest dist/movo-*.zip is unpacked into a fresh folder
under %TEMP% (another drive than this repo's), then

1. movo.exe --wav on a sample (the model from the folder): text within check_wav.MAX_WER of the saved text;
   with --realtime (fed as a microphone would) the wait after the end of the audio and the peak memory are printed,
2. movo.exe started as a user starts it on a new PC (no settings file): tray icon, the settings window opens by
   itself listening for a button, no error box; every DLL it loaded comes from Windows (nothing from this repo, the
   cargo registry or the user's folders; DLLs drivers inject, such as audio software under ProgramData, are listed);
   idle memory printed; the settings file is written next to the exe with the defaults and no button; Вийти ends it
   and removes the icon,
3. the speaker models, their DLLs and licences are in the folder, and movo.exe --record-feed on
   samples/dialog/uk-mixed writes record.md with at least two speakers (the models and DLLs from the folder).
4. movo-cli.exe answers an MCP client from the folder: its tools are listed, the records are closed until the user opens
   them.

python -X utf8 tools/check_portable.py [--zip dist/movo-<version>.zip] [--report dev-docs/checks-latest.md]

Windows open inactive and off screen (MOVO_QUIET_WINDOWS); runs beside the daily copy. --report replaces the
"Portable build" section of that file with the measurements. The folder and the started process are removed at the
end, also after a failure.
"""
import argparse
import ctypes
import ctypes.wintypes as wt
import datetime
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from check_app import PMC, icon_shown, until, windows_of, windows_title  # noqa: E402
from check_wav import EXPECTED, MAX_WER, key  # noqa: E402
from compare_wav import ROOT, wer, words  # noqa: E402

u = ctypes.windll.user32
k = ctypes.windll.kernel32
psapi = ctypes.windll.psapi
k.OpenProcess.restype = wt.HANDLE
psapi.EnumProcessModules.argtypes = [wt.HANDLE, ctypes.c_void_p, wt.DWORD, ctypes.POINTER(wt.DWORD)]
psapi.GetModuleFileNameExW.argtypes = [wt.HANDLE, wt.HMODULE, wt.LPWSTR, wt.DWORD]
SAMPLE = ("samples/tg-crop-12-32.wav", {"gain": "off"})
WINDOWS_DIR = Path(os.environ.get("SystemRoot", r"C:\Windows")).resolve()
fails: list[str] = []
facts: dict[str, str] = {}


def check(ok: bool, what: str):
    print(("PASS " if ok else "FAIL ") + what, flush=True)
    if not ok:
        fails.append(what)


def memory(pid: int) -> PMC:
    h = k.OpenProcess(0x1000 | 0x0010, False, pid)  # QUERY_LIMITED_INFORMATION | VM_READ
    m = PMC(ctypes.sizeof(PMC))
    if h:
        psapi.GetProcessMemoryInfo(h, ctypes.byref(m), m.cb)
        k.CloseHandle(h)
    return m


def modules(pid: int) -> list[str]:
    h = k.OpenProcess(0x0400 | 0x0010, False, pid)  # QUERY_INFORMATION | VM_READ
    handles, need, buf, out = (wt.HMODULE * 2048)(), wt.DWORD(), ctypes.create_unicode_buffer(1024), []
    if not h:
        return out
    if psapi.EnumProcessModules(h, handles, ctypes.sizeof(handles), ctypes.byref(need)):
        for m in handles[: need.value // ctypes.sizeof(wt.HMODULE)]:
            if psapi.GetModuleFileNameExW(h, m, buf, 1024):
                out.append(buf.value)
    k.CloseHandle(h)
    return out


def wav(exe: Path, realtime: bool) -> tuple[subprocess.CompletedProcess, float]:
    """Runs --wav on the sample; returns the run and its peak working set in MB."""
    wav_file, opts = SAMPLE
    args = [str(exe), "--wav", str(ROOT / wav_file)] + [a for n, v in opts.items() for a in (f"--{n}", v)]
    p = subprocess.Popen(args + (["--realtime"] if realtime else []), stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                         text=True, encoding="utf-8", cwd=exe.parent)
    peak = 0.0
    while p.poll() is None:
        peak = max(peak, memory(p.pid).peak_ws / 2**20)
        time.sleep(0.2)
    out, err = p.communicate()
    return subprocess.CompletedProcess(args, p.returncode, out, err), peak


def steps(zip_path: Path, tmp: Path, started: list):
    with zipfile.ZipFile(zip_path) as z:
        z.extractall(tmp)
    root = next(tmp.iterdir())
    exe = root / "movo.exe"
    print(f"{zip_path.name} → {root}", flush=True)
    facts["zip"] = f"{zip_path.stat().st_size / 2**20:.0f} MB"
    facts["folder"] = f"{sum(f.stat().st_size for f in root.rglob('*') if f.is_file()) / 2**20:.0f} MB"
    facts["exe"] = f"{exe.stat().st_size / 2**20:.1f} MB"

    # 4. what agents run (first: the quickest)
    asks = [{"method": "initialize", "params": {"protocolVersion": "2025-11-25"}}, {"method": "tools/list"},
            {"method": "tools/call", "params": {"name": "list_records"}}]
    sent = "".join(json.dumps({"jsonrpc": "2.0", "id": n, **a}) + "\n" for n, a in enumerate(asks))
    r = subprocess.run([str(root / "movo-cli.exe"), "mcp"], input=sent, capture_output=True, text=True, encoding="utf-8",
                       timeout=30, cwd=tmp, env={**os.environ, "MOVO_RECORDS_DIR": str(tmp / "no-records")})
    got = [json.loads(ln).get("result", {}) for ln in r.stdout.splitlines()]
    check(r.returncode == 0 and len(got) == 3 and len(got[1].get("tools", [])) == 5 and got[2].get("isError") is True,
          f"movo-cli.exe mcp lists its tools and opens no record by itself (exit {r.returncode})")

    # 1. recognition from the folder
    have_sample = EXPECTED.exists() and (ROOT / SAMPLE[0]).exists()
    if not have_sample:
        print("SKIP recognition from the unpacked folder: samples/ (private recordings) is not in this clone", flush=True)
    saved = json.loads(EXPECTED.read_text(encoding="utf-8"))[key(*SAMPLE)] if have_sample else ""
    for realtime in ((False, True) if have_sample else ()):
        r, peak = wav(exe, realtime)
        lines = [ln for ln in r.stdout.splitlines() if ln.strip()]
        i = next((n for n, ln in enumerate(lines) if ln.startswith("audio=")), None)
        text = lines[i + 1] if i is not None and i + 1 < len(lines) else ""
        e = wer(words(saved), words(text))
        mode = "--realtime" if realtime else "--wav"
        check(r.returncode == 0 and e <= MAX_WER, f"{mode} {SAMPLE[0]}: WER {e:.0%} vs saved (max {MAX_WER:.0%})"
              + (f" {r.stderr.strip()[-200:]}" if r.returncode else ""))
        if realtime and i is not None:
            wait = re.search(r"finish\+wait=([\d.]+)s", lines[i])
            facts["wait after the end of speech"] = f"{float(wait.group(1)):.2f} s" if wait else "?"
            facts["peak memory while recognizing"] = f"{peak:.0f} MB"
            print(f"     {lines[i]}; peak working set {peak:.0f} MB", flush=True)

    # 2. first start on a new PC
    quiet = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "MOVO_SEPARATE": "1"}
    started.append(subprocess.Popen([str(exe)], cwd=root, env=quiet))
    pid = started[-1].pid
    tray = until(lambda: windows_of(pid, "movo-tray"), 30)
    check(bool(tray), "tray window of the portable exe")
    if not tray:
        return
    check(until(lambda: icon_shown(tray[0]), 5), "icon in the notification area")
    check(bool(until(lambda: windows_of(pid, "Window Class", windows_title()), 20)),
          "no settings yet: the settings window opens by itself")
    time.sleep(1.0)
    check(not windows_of(pid, "#32770"), "no error message box")
    mods = modules(pid)
    others = [m for m in mods if not Path(m).resolve().is_relative_to(WINDOWS_DIR) and Path(m).resolve() != exe.resolve()]
    ours = [ROOT.resolve(), (Path.home() / ".cargo").resolve(), Path.home().resolve(), root.resolve()]
    bad = [m for m in others if any(Path(m).resolve().is_relative_to(o) for o in ours)]
    check(len(mods) > 10 and not bad, f"no DLL from this repo, cargo, the user's folders or beside the exe {bad}")
    print(f"     {len(mods)} modules; injected by drivers / other software: {[Path(m).name for m in others]}", flush=True)
    m = memory(pid)
    facts["idle memory"] = f"working set {m.ws / 2**20:.0f} MB, private {m.private / 2**20:.0f} MB"
    print(f"     idle memory: {facts['idle memory']}", flush=True)
    u.PostMessageW(tray[0], 0x0111, 3, 0)  # Вийти
    try:
        started[-1].wait(10)
        check(started[-1].returncode == 0, f"Вийти ends it (exit {started[-1].returncode})")
    except subprocess.TimeoutExpired:
        check(False, "Вийти ends it")
    check(not icon_shown(tray[0]), "icon removed")
    written = json.loads((root / "movo.json").read_text(encoding="utf-8")) if (root / "movo.json").exists() else None
    check(written is not None and not written.get("trigger") and written.get("model") == "models/en-ru-uk.tzf",
          f"settings written next to the exe with the defaults, no button yet ({sorted(written or {})[:4]}…)")

    # 3. a call record with speaker labels: the models and DLLs from the folder
    shipped = ["models/segmentation.onnx", "models/embedding.onnx", "sherpa-onnx-c-api.dll", "onnxruntime.dll",
               "LICENSES/pyannote-segmentation-3.0-MIT.txt", "LICENSES/3D-Speaker-CAMPP-VoxCeleb-model-card.md",
               "LICENSES/onnxruntime-MIT.txt", "LICENSES/Apache-2.0.txt"]
    check(all((root / f).is_file() for f in shipped), f"speaker models, DLLs and their licences in the folder "
          f"{[f for f in shipped if not (root / f).is_file()]}")
    dialog = ROOT / "samples" / "dialog" / "uk-mixed"
    if not (dialog / "me.wav").exists():
        print("SKIP call record from the unpacked folder: samples/ (private recordings) is not in this clone", flush=True)
        return
    rec = tmp / "record"
    r = subprocess.run([str(exe), "--record-feed", str(rec), "--me", str(dialog / "me.wav"), "--them",
                        str(dialog / "them.wav")], cwd=root, capture_output=True, text=True, encoding="utf-8",
                       timeout=900)
    meta = json.loads((rec / "meta.json").read_text(encoding="utf-8")) if (rec / "meta.json").exists() else {}
    check(r.returncode == 0 and meta.get("state") == "done" and (rec / "record.md").is_file(),
          f"--record-feed uk-mixed: record.md written (exit {r.returncode}{', ' + r.stderr.strip()[-200:] if r.returncode else ''})")
    check(meta.get("speakers", 0) >= 2, f"speaker labels from the shipped models: {meta.get('speakers')} speakers")
    facts["call record (uk-mixed)"] = f"{meta.get('duration_s', 0):.0f} s audio, {meta.get('speakers')} speakers"


def report(path: Path, version: str):
    rows = "\n".join(f"| {n} | {v} |" for n, v in facts.items())
    block = (f"## Portable build\n\n{datetime.datetime.now():%Y-%m-%d %H:%M}, version {version} "
             f"(tools/check_portable.py: unpacked zip, sample {SAMPLE[0]}, this PC)\n\n"
             f"| measure | value |\n|---|---|\n{rows}\n")
    text = path.read_text(encoding="utf-8") if path.exists() else "# Checks of the Movo\n"
    text = re.sub(r"\n## Portable build\n.*?(?=\n## |\Z)", "", text, flags=re.S).rstrip("\n")
    path.write_text(text + "\n\n" + block, encoding="utf-8", newline="\n")
    print(f"measurements written to {path}")


def main():
    zips = sorted((ROOT / "dist").glob("movo-*.zip"), key=lambda p: p.stat().st_mtime)
    p = argparse.ArgumentParser()
    p.add_argument("--zip", type=Path, default=zips[-1] if zips else None)
    p.add_argument("--report", type=Path)
    a = p.parse_args()
    if not a.zip:
        sys.exit("no dist/movo-*.zip: run tools/make_portable.py first")
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-portable-check-"))
    started: list = []
    try:
        steps(a.zip, tmp, started)
    finally:
        for pr in started:
            if pr.poll() is None:
                pr.kill()
                pr.wait(5)
        shutil.rmtree(tmp, ignore_errors=True)
        print(f"removed {tmp}" if not tmp.exists() else f"could not remove {tmp}", flush=True)
    if a.report and not fails:
        report(a.report, a.zip.stem.removeprefix("movo-"))
    print("all passed" if not fails else f"FAILED: {fails}")
    sys.exit(1 if fails else 0)


if __name__ == "__main__":
    main()
