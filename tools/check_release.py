"""Checks the installer and updates as a user meets them, in a temporary folder, without input or focus.

python -X utf8 tools/check_release.py

Needs the portable folder (tools/make_portable.py). Packs it three times with tools/make_release.py under its own id
(movo-check, no shortcuts) into a temporary update feed: as 2.0.0, 2.0.1 and 2.0.2. Then:
  Setup.exe --silent installs 2.0.0 into a temporary folder (a silent install does not start it: the stub its Start
  menu shortcut runs does, windows open off screen and inactive through
  MOVO_QUIET_WINDOWS; updates come from the feed through MOVO_UPDATES); its first start makes the settings folder
  and file with no message box; a settings file an earlier version kept
  above the program's folder is taken over into the user's settings folder (MOVO_SETTINGS_DIR, a temporary one in
  place of %AppData%\\Movo), and those settings are kept through what follows;
  started again with 2.0.1 in the feed and both update switches off, it looks for nothing until Перевірити оновлення
  (id 9, the menu's line) opens the settings window and finds it, not downloading it; the tray's update line (id 4)
  opens «Що нового», its Оновити й перезапустити (id 7, as the window sends it) downloads it and quits, Update.exe
  applies 2.0.1 and starts it again with its window open, the settings are still there; all that while an agent runs
  its movo-cli.exe;
  with both switches on 2.0.2 is downloaded and installed by itself while nobody uses the copy, which starts again
  without a window;
  Setup.exe run again over the install keeps them too;
  uninstalling removes the folder and the copy's entry in the installed programs, leaves the settings and the user's
  own start-with-Windows value as they were.
Everything it made (processes from the folder, the install, the feed) is removed after, also on failure.
"""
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


def pids(exe: Path) -> list[int]:
    """Processes running this very exe."""
    ps = ("Get-Process movo -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq '" + str(exe) + "' } | "
          "ForEach-Object { $_.Id }")
    r = subprocess.run(["pwsh", "-NoProfile", "-Command", ps], capture_output=True, text=True)
    return [int(x) for x in r.stdout.split()]


def release(feed: Path, version: str):
    subprocess.run([sys.executable, "-X", "utf8", str(ROOT / "tools" / "make_release.py"), "--version", version,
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
    last = [0.0]

    def chosen():
        if time.monotonic() - last[0] > 2:
            last[0] = time.monotonic()
            check_app.u.PostMessageW(tray, 0x0111, 7, 0)
        return version_of(root) == "2.0.1"
    check(bool(until(chosen, 90)), f"Оновити й перезапустити applies 2.0.1 ({version_of(root)!r})")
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

    release(feed, "2.0.2")
    s["check_updates"] = s["auto_update"] = True
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    subprocess.Popen([str(exe)], env=env)
    before = until(lambda: pids(exe), 30)
    check(bool(until(lambda: version_of(root) == "2.0.2", 120)), f"both switches on: 2.0.2 installs by itself ({version_of(root)!r})")
    again = until(lambda: [p for p in pids(exe) if p not in (before or [])], 30)
    check(bool(again), "and Movo starts again")
    if again:
        tray_of(again[0])
        check(not until(windows, 5), "updated by itself, it opens no window")
    quit_app(exe)
    s = json.loads(settings.read_text(encoding="utf-8"))
    check(s.get("update_tried") == "2.0.2" and s.get("trigger") == "key:135", "the version tried is kept, the settings too")

    # Setup run again over the install (a reinstall) replaces the whole install folder
    s["overlay_size"] = 140
    settings.write_text(json.dumps(s, ensure_ascii=False, indent=2), encoding="utf-8")
    subprocess.run([str(feed / f"{ID}-win-Setup.exe"), "--silent", "--installto", str(root)], env=env, timeout=180)
    check(version_of(root) == "2.0.2", f"Setup run again installs over the copy ({version_of(root)!r})")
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


def main():
    if not (ROOT / "dist").glob("movo-*/movo.exe"):
        sys.exit("run tools/make_portable.py first")
    tmp = Path(tempfile.mkdtemp(prefix="tinyasr-release-check-"))
    feed, root = tmp / "feed", tmp / "install"
    # the user's own settings folder (%AppData%\Movo) is never touched: the copy keeps its settings in the temporary one
    env = {**os.environ, "MOVO_QUIET_WINDOWS": "1", "MOVO_SEPARATE": "1", "MOVO_UPDATES": str(feed),
           "MOVO_SETTINGS_DIR": str(tmp / "user-settings")}
    try:
        steps(feed, root, env)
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
    print("all passed" if not check_app.fails else f"FAILED: {check_app.fails}")
    sys.exit(1 if check_app.fails else 0)


if __name__ == "__main__":
    main()
