"""Checks the installer and updates as a user meets them, in a temporary folder, without input or focus.

python -X utf8 tools/check_release.py [--app dist/movo-<version>] [--old <portable folder>]

Needs the portable folder --app (tools/make_portable.py). Packs it four times with tools/make_release.py under its own id
(movo-check, no shortcuts) into a temporary update feed: as 2.0.0, 2.0.1, 2.0.2 and 2.0.3. Then:
  Setup.exe --silent installs 2.0.0 into a temporary folder (a silent install does not start it: the stub its Start
  menu shortcut runs does, windows open off screen and inactive through
  MOVO_QUIET_WINDOWS; updates come from the feed through MOVO_UPDATES); its first start makes the settings folder
  and file with no message box; a settings file an earlier version kept
  above the program's folder is taken over into the user's settings folder (MOVO_SETTINGS_DIR, a temporary one in
  place of %AppData%\\Movo), and those settings are kept through what follows;
  started again with 2.0.1 in the feed and both update switches off, it looks for nothing until Перевірити оновлення
  (id 9, the menu's line) opens the settings window and finds it, not downloading it; the tray's update line (id 4)
  opens «Що нового», its Оновити й перезапустити (id 7, as the window sends it), pressed once while a conversation is recorded,
  downloads it and waits; once the recording (id 5) is stopped it quits by itself, Update.exe
  applies 2.0.1 and starts it again with its window open, the settings are still there; all that while an agent runs
  its movo-cli.exe;
  2.0.2, already downloaded by itself, is asked for in the same way during a recording and comes after it;
  with both switches on 2.0.3 is downloaded and installed by itself while nobody uses the copy, which starts again
  without a window;
  Setup.exe run again over the install keeps them too;
  uninstalling removes the folder and the copy's entry in the installed programs, leaves the settings and the user's
  own start-with-Windows value as they were.
With --old (the folder of a released version, kept in dist/) that version comes first: installed, its first start makes
  the settings, a record, people, replacements, agents' rules, a dictation and a model stand in a temporary %AppData%;
  it installs the new version by itself, and all of these are the same after it; its movo-cli reads the record; with the
  data in a folder of the person's own, uninstalling deletes the model there and nothing else.
Everything it made (processes from the folder, the install, the feed) is removed after, also on failure.
"""
import argparse
import json
import re
import os
import shutil
import subprocess
import sys
import tempfile
import time
import winreg
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_app  # noqa: E402
from check_app import check, icon_shown, until, windows_of  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
ID = "movo-check"
UNINSTALL_KEY = rf"Software\Microsoft\Windows\CurrentVersion\Uninstall\{ID}"
EXE = "movo.exe"
# recorded instead of the user's microphone
SILENT = "CABLE Output (VB-Audio Virtual Cable)"
APP = ROOT / "dist" / f"movo-{check_app.VERSION}"


def pids(exe: Path) -> list[int]:
    """Processes running this very exe."""
    ps = ("Get-Process movo -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq '" + str(exe) + "' } | "
          "ForEach-Object { $_.Id }")
    r = subprocess.run(["pwsh", "-NoProfile", "-Command", ps], capture_output=True, text=True)
    return [int(x) for x in r.stdout.split()]


def release(feed: Path, version: str, app: Path | None = None):
    subprocess.run([sys.executable, "-X", "utf8", str(ROOT / "tools" / "make_release.py"), "--version", version,
                    "--from", str(app or APP),
                    "--out", str(feed), "--id", ID, "--no-shortcuts"], check=True, stdout=subprocess.DEVNULL)


def uninstall_entry() -> bool:
    try:
        winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY).Close()
        return True
    except FileNotFoundError:
        return False


def tray_of(pid: int):
    t = until(lambda: windows_of(pid, "movo-tray"), 30)
    return t[0] if t else None


def quit_app(exe: Path):
    for pid in pids(exe):
        for h in windows_of(pid, "movo-tray"):
            check_app.u.PostMessageW(h, 0x0111, 3, 0)  # Вийти
    until(lambda: not pids(exe), 15)


def version_of(root: Path) -> str:
    v = root / "current" / "sq.version"
    if not v.is_file():
        return ""
    text = v.read_text(encoding="utf-8", errors="replace")

    m = re.search(r"<version>([^<]+)</version>", text)
    return m.group(1) if m else ""


def agent(root: Path, env: dict) -> subprocess.Popen:
    """movo-cli as an agent keeps it running, on a records folder of its own."""
    return subprocess.Popen([str(root / "current" / "movo-cli.exe"), "mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            text=True, encoding="utf-8", cwd=root.parent,
                            env={**env, "MOVO_RECORDS_DIR": str(root.parent / "no-records")})


def answers(p: subprocess.Popen) -> bool:
    try:
        p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}}) + "\n")
        p.stdin.flush()
        return "result" in json.loads(p.stdout.readline() or "{}")
    except OSError:
        return False


def press_while_recording(root: Path, env: dict, tray, version: str, downloaded):
    """Оновити й перезапустити pressed once while a conversation is recorded: kept, and done after the recording."""
    exe, was = root / "current" / EXE, version_of(root)
    records, running = Path(env["APPDATA"]) / "Movo" / "records", pids(exe)
    going = lambda: any(json.loads(f.read_text(encoding="utf-8")).get("state") == "recording" for f in records.glob("*/meta.json"))  # noqa: E731
    how = "already downloaded" if downloaded() else "not downloaded yet"
    check_app.u.PostMessageW(tray, 0x0111, 5, 0)
    check(bool(until(going, 15)), "a conversation is being recorded")
    check_app.u.PostMessageW(tray, 0x0111, 7, 0)
    check(bool(until(downloaded, 60)), f"Оновити й перезапустити pressed meanwhile ({version} {how})")
    check(not until(lambda: version_of(root) != was or pids(exe) != running, 12) and going(), "it does not break the recording")
    check_app.u.PostMessageW(tray, 0x0111, 5, 0)
    check(bool(until(lambda: version_of(root) == version, 60)),
          f"after the recording {version} is applied without another press ({version_of(root)!r})")


def steps(feed: Path, root: Path, env: dict):
    release(feed, "2.0.0")
    run_before = check_app.run_value()
    subprocess.run([str(feed / f"{ID}-win-Setup.exe"), "--silent", "--installto", str(root)], env=env, timeout=180)
    exe = root / "current" / EXE
    check(exe.is_file() and (root / "Update.exe").is_file(), "Setup.exe installs into the chosen folder")
    check(version_of(root) == "2.0.0", f"version 2.0.0 installed ({version_of(root)!r})")
    check((root / EXE).is_file(), "the stub a shortcut starts sits above the program's folder")
    settings = Path(env["MOVO_SETTINGS_DIR"]) / "movo.json"
    # a fresh install: no settings anywhere, the settings folder not there yet
    subprocess.Popen([str(root / EXE)], env=env)
    started = until(lambda: pids(exe), 30)
    check(bool(started) and bool(until(settings.is_file, 10)), "first start makes the settings folder and file")
    check(not windows_of(started[0], "#32770") if started else False, "no message box at the first start")
    quit_app(exe)
    settings.unlink(missing_ok=True)
    # settings an earlier version kept above the program's folder
    old = root / "movo.json"
    old.write_text(json.dumps({"trigger": "key:135", "overlay_size": 130, "my_note": 1}), encoding="utf-8")
    subprocess.Popen([str(root / EXE)], env=env)
    started = until(lambda: pids(exe), 30)
    check(bool(started), "the stub starts the installed copy")
    if not started:
        return
    tray = tray_of(started[0])
    check(bool(tray) and until(lambda: icon_shown(tray), 5), "its tray icon shows")
    check(bool(until(settings.is_file, 10)) and not (root / "current" / "movo.json").exists(),
          "settings in the user's own folder, not in the program's")
    quit_app(exe)
    check(not pids(exe), "Вийти ends it")
    s = json.loads(settings.read_text(encoding="utf-8"))
    check(s.get("overlay_size") == 130 and s.get("trigger") == "key:135" and s.get("my_note") == 1,
          "settings kept above the program by an earlier version are taken over")

    release(feed, "2.0.1")
    check(any(f.name.endswith("2.0.1-delta.nupkg") for f in feed.iterdir()), "2.0.1 comes with a delta from 2.0.0")
    s["check_updates"] = s["auto_update"] = False
    s["input_device"], s["mic_only_recording"] = SILENT, True
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    # where a downloaded model is kept (crates/catalog, store.rs)
    model = settings.parent / "models" / "parakeet-uk" / "tokens.txt"
    model.parent.mkdir(parents=True)
    model.write_text("a model file", encoding="utf-8")
    subprocess.Popen([str(exe)], env=env)
    started = until(lambda: pids(exe), 30)
    tray = tray_of(started[0]) if started else None
    packages = root / "packages"
    # the delta arrives first; the full package rebuilt from it means the download is done
    downloaded = lambda: packages.is_dir() and any(packages.glob("*2.0.1-full.nupkg"))  # noqa: E731
    check(not until(downloaded, 8), "with updating off nothing is looked for by itself")
    if tray:
        check_app.u.PostMessageW(tray, 0x0111, 9, 0)  # the menu's line; the window's button sends 8
        shown = lambda: windows_of(started[0], "Window Class", check_app.SETTINGS_TITLE)  # noqa: E731
        check(bool(until(shown, 10)), "Перевірити оновлення in the menu opens the settings window")
    if not tray:
        return
    check(not until(downloaded, 8), "a found version is not downloaded by itself")
    check(version_of(root) == "2.0.0", "nothing changes before the update line is chosen")
    for w in shown():
        check_app.u.PostMessageW(w, 0x0010, 0, 0)
    until(lambda: not shown(), 5)

    def opened():
        # the line shows once the version is found; until then choosing it does nothing
        check_app.u.PostMessageW(tray, 0x0111, 4, 0)
        # a window titled Movo besides the tray's own hidden one
        return bool(until(lambda: len(windows_of(started[0], None, "Movo")) > len(windows_of(started[0], "movo-tray")), 2))
    check(bool(until(opened, 90)), "the update line opens «Що нового»")
    check(version_of(root) == "2.0.0", "opening it changes nothing yet")

    cli = agent(root, env)
    check(answers(cli), "an agent runs movo-cli of the installed copy")
    press_while_recording(root, env, tray, "2.0.1", downloaded)
    again = until(lambda: pids(exe), 30)
    check(bool(again) and (not started or again[0] != started[0]), "and starts it again")
    windows = lambda: windows_of(pids(exe)[0], "Window Class", check_app.SETTINGS_TITLE) if pids(exe) else []  # noqa: E731
    check(bool(until(windows, 20)), "updated at the person's word, it opens its window")
    s = json.loads(settings.read_text(encoding="utf-8"))
    check(s.get("overlay_size") == 130 and s.get("trigger") == "key:135", "settings kept through the update")
    check(model.is_file(), "a downloaded model kept through the update")
    print(f"     the agent's movo-cli after the update: {'runs on' if cli.poll() is None else f'ended ({cli.returncode})'}")
    cli.kill()
    cli.wait()
    cli = agent(root, env)
    check(answers(cli), "updated while an agent ran movo-cli: started again, it answers")
    cli.kill()
    cli.wait()
    quit_app(exe)

    # downloaded by itself, but not installed by itself: that was tried before
    release(feed, "2.0.2")
    s["check_updates"] = s["auto_update"] = True
    s["update_tried"] = "2.0.2"
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    subprocess.Popen([str(exe)], env=env)
    started = until(lambda: pids(exe), 30)
    tray = tray_of(started[0]) if started else None
    second = lambda: any(packages.glob("*2.0.2-full.nupkg"))  # noqa: E731
    check(bool(until(second, 90)), "2.0.2 is downloaded by itself")
    time.sleep(5)  # the download is announced to the program a moment after the file is there
    press_while_recording(root, env, tray, "2.0.2", second)
    until(lambda: [p for p in pids(exe) if p not in (started or [])], 30)
    quit_app(exe)

    release(feed, "2.0.3")
    s["check_updates"] = s["auto_update"] = True
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    subprocess.Popen([str(exe)], env=env)
    before = until(lambda: pids(exe), 30)
    check(bool(until(lambda: version_of(root) == "2.0.3", 120)), f"both switches on: 2.0.3 installs by itself ({version_of(root)!r})")
    again = until(lambda: [p for p in pids(exe) if p not in (before or [])], 30)
    check(bool(again), "and Movo starts again")
    if again:
        tray_of(again[0])
        check(not until(windows, 5), "updated by itself, it opens no window")
    quit_app(exe)
    s = json.loads(settings.read_text(encoding="utf-8"))
    check(s.get("update_tried") == "2.0.3" and s.get("trigger") == "key:135", "the version tried is kept, the settings too")

    # Setup run again over the install (a reinstall) replaces the whole install folder
    s["overlay_size"] = 140
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    subprocess.run([str(feed / f"{ID}-win-Setup.exe"), "--silent", "--installto", str(root)], env=env, timeout=180)
    check(version_of(root) == "2.0.3", f"Setup run again installs over the copy ({version_of(root)!r})")
    quit_app(exe)  # a reinstall may start it
    s = json.loads(settings.read_text(encoding="utf-8"))
    check(s.get("overlay_size") == 140 and s.get("trigger") == "key:135", "settings kept through a reinstall")
    check(model.is_file(), "a downloaded model kept through a reinstall")

    check(uninstall_entry(), "listed in the installed programs")
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY) as k:
            publisher = winreg.QueryValueEx(k, "Publisher")[0]
    except FileNotFoundError:
        publisher = None
    check(publisher == "Web Revizor", f"published by Web Revizor ({publisher!r})")
    subprocess.run([str(root / "Update.exe"), "--silent", "uninstall"], env=env, timeout=120)
    check(bool(until(lambda: not (root / "current").exists(), 30)), "uninstalling removes the program")
    check(not uninstall_entry(), "and its entry in the installed programs")
    check(not model.parent.parent.exists(), "the downloaded model goes with it")
    check(settings.is_file(), "the user's settings stay after uninstalling, for a later install")
    check(check_app.run_value() == run_before, "the user's start-with-Windows value stays as it was")


def tree(folder: Path) -> dict[str, bytes]:
    return {f.relative_to(folder).as_posix(): f.read_bytes() for f in folder.rglob("*") if f.is_file()} if folder.is_dir() else {}


def upgrade(feed: Path, root: Path, env: dict, old: Path):
    exe, home = root / "current" / EXE, Path(env["APPDATA"]) / "Movo"
    settings, text = home / "movo.json", "Привіт, «світ» 'x' \"y\" C:\\нова <b class=\"x\">м'ята</b>"
    release(feed, "1.0.0", old)
    subprocess.run([str(feed / f"{ID}-win-Setup.exe"), "--silent", "--installto", str(root)], env=env, timeout=180)
    subprocess.Popen([str(exe)], env=env)
    check(bool(until(settings.is_file, 30)), f"the old version ({old.name}) is installed and makes its settings")
    until(lambda: pids(exe) and tray_of(pids(exe)[0]), 20)
    quit_app(exe)
    s = json.loads(settings.read_text(encoding="utf-8"))
    s.update({"trigger": "key:135", "overlay_size": 130, "check_updates": True, "auto_update": True, "ui_language": "uk"})
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    meta = {"version": 1, "started": "2026-12-01T08:00:00Z", "app": "Zoom", "source": "process", "duration_s": 40, "state": "done", "speakers": 1,
            "title": text, "names": {"speaker:1": "Олена"}, "people": {"speaker:1": 2}, "categories": [1]}
    put = {"records/2026-12-01_10-00-00/meta.json": meta,
           "records/2026-12-01_10-00-00/record.md": f"# Запис\n\n`00:00:00` **Мовець 1:** {text}\n",
           "records/people.json": {"version": 1, "next": 3, "categories": [{"id": 1, "name": "Робота"}], "people": [{"id": 2, "name": "Олена", "categories": [1]}]},
           "records/access.json": {"version": 1, "on": True, "categories": {"1": "read"}, "people": {}, "limits": {}},
           "replacements.json": {"version": 1, "dictation": True, "records": True, "list": [{"heard": ["слово"], "write": text}]},
           "dictations/a.txt": text, "models/parakeet-uk/tokens.txt": "a model file"}
    for name, what in put.items():
        (home / name).parent.mkdir(parents=True, exist_ok=True)
        (home / name).write_text(what if isinstance(what, str) else json.dumps(what, ensure_ascii=False), encoding="utf-8", newline="\n")
    before = {n: b for n, b in tree(home).items() if n in put}
    release(feed, "1.0.1")
    subprocess.Popen([str(exe)], env=env)
    first = until(lambda: pids(exe), 30) or []
    check(bool(until(lambda: version_of(root) == "1.0.1", 150)), f"it installs the new version by itself ({version_of(root)!r})")
    check(exe.read_bytes() == (APP / EXE).read_bytes(), "the program is the new build")
    again = until(lambda: [p for p in pids(exe) if p not in first], 30)
    check(bool(again) and bool(tray_of(again[0])), "and runs")
    check(not windows_of(again[0], "#32770") if again else False, "with no message box")
    time.sleep(3)
    after = tree(home)
    changed = [n for n in before if after.get(n) != before[n]]
    check(not changed, f"records, people, replacements, agents' rules, dictations and the model are the same ({changed or len(before)})")
    now = json.loads(settings.read_text(encoding="utf-8"))
    lost = {k: (v, now.get(k)) for k, v in s.items() if now.get(k) != v and k not in ("update_tried", "last_seen_version")}
    check(not lost, f"every setting is kept ({lost or len(s)})")
    check(not now.get("emoji") and not now.get("data_dir"), "what is new is off")
    check(now.get("look") == s.get("look", "windows"), f"the window keeps the look it had ({now.get('look')!r})")
    r = subprocess.run([str(exe.with_name("movo-cli.exe")), "list"], env=env, capture_output=True, text=True, encoding="utf-8", timeout=30)
    check("2026-12-01_10-00-00" in r.stdout and json.loads(r.stdout).get("total") == 1, "the new movo-cli reads the record under the old rules")
    quit_app(exe)

    # the data in a folder of the person's own
    own = feed.parent / "дані 'x'"
    own.mkdir()
    for part in ("records", "models", "dictations"):
        shutil.move(home / part, own / part)
    (own / "photo.txt").write_text(text, encoding="utf-8")
    settings.write_text(json.dumps({**now, "data_dir": str(own)}, ensure_ascii=False), encoding="utf-8")
    kept = {n: b for n, b in tree(own).items() if not n.startswith("models/")}
    subprocess.run([str(root / "Update.exe"), "--silent", "uninstall"], env=env, timeout=120)
    check(bool(until(lambda: not (root / "current").exists(), 30)), "uninstalled")
    left = tree(own)
    check(left == kept, f"of the folder with the data only the downloaded model goes ({sorted(set(left) ^ set(kept)) or len(left)})")


def apart(part, **own):
    """Runs a part in a temporary folder of its own and cleans up after it. `own`: variables naming folders inside it."""
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-release-check-"))
    feed, root = tmp / "feed", tmp / "install"
    # the user's own %AppData% is never touched, the uninstalling at the end included: it deletes downloaded models
    env = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "MOVO_SEPARATE": "1", "MOVO_UPDATES": str(feed), "APPDATA": str(tmp / "appdata"),
           **{k: str(tmp / v) for k, v in own.items()}}
    for k in ("MOVO_SETTINGS_DIR", "MOVO_RECORDS_DIR"):
        if k not in own:
            env.pop(k, None)
    (tmp / "appdata").mkdir()
    try:
        part(feed, root, env)
    finally:
        exe = root / "current" / EXE
        quit_app(exe)
        for pid in pids(exe):
            subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], capture_output=True)
        if (root / "Update.exe").is_file():
            subprocess.run([str(root / "Update.exe"), "--silent", "uninstall"], env=env, timeout=120, capture_output=True)
        if uninstall_entry():
            winreg.DeleteKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY)
        # a process ending a moment ago may still hold the folder
        until(lambda: (shutil.rmtree(tmp, ignore_errors=True), not tmp.exists())[1], 30)
        check(not tmp.exists() and not uninstall_entry(), "nothing left behind")


def main():
    global APP
    p = argparse.ArgumentParser()
    p.add_argument("--app", type=Path, default=APP)
    p.add_argument("--old", type=Path)
    p.add_argument("--only", choices=["upgrade"])
    a = p.parse_args()
    APP = a.app.resolve()
    if not (APP / EXE).is_file():
        sys.exit(f"no portable folder at {APP}: run tools/make_portable.py first")
    if a.only != "upgrade":
        apart(steps, MOVO_SETTINGS_DIR="user-settings")
    if a.old:
        apart(lambda feed, root, env: upgrade(feed, root, env, a.old.resolve()))
    elif a.only != "upgrade":
        print("SKIP the update from a released version: no --old")
    print("all passed" if not check_app.fails else f"FAILED: {check_app.fails}")
    sys.exit(1 if check_app.fails else 0)


if __name__ == "__main__":
    main()
