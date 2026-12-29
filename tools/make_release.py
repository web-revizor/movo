"""Makes the installer, the updatable portable zip and the update packages of the dictation from the portable folder.

python -X utf8 tools/make_release.py [--from <portable folder>] [--version X.Y.Z] [--out dist/releases]
  [--id ID] [--no-shortcuts]

Takes --from, by default dist/movo-<version from crates/app/Cargo.toml>/ (made by tools/make_portable.py; run that first) and
runs Velopack's vpk (a repository-local dotnet tool, dotnet-tools.json; `dotnet tool restore` installs it) on it.
Writes into --out, which keeps earlier releases so each new one gets a delta package from the one before:
  <id>-win-Setup.exe           installs for the current user into %LocalAppData%\\<id> (no admin), Start menu shortcut
  <id>-win-Portable.zip        the same program unpacked anywhere, updating itself
  <id>-<v>-full.nupkg, <id>-<v>-delta.nupkg, releases.win.json, assets.win.json   what installed copies update from
The packages carry the changelog, every version in both languages, as their release notes (dist/release-notes.md, made
here by changelog_files.py).
Publishing them (a GitHub release with these files) is a separate step.

APP_ID never changes once a release is out: installed copies find their updates by it. --id gives checks their own
id, so a test install never meets a real one; --version packs the same folder as another version (checks of updates).
"""
import argparse
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import changelog_files  # noqa: E402
from make_portable import ROOT, version  # noqa: E402

APP_ID = "movo"
TITLE = "Movo"
PUBLISHER = "Web Revizor"  # the publisher Windows shows in Installed apps
ICON = ROOT / "crates" / "app" / "icons" / "app.ico"
# the window of Setup.exe while it installs: the picture and the bar over it
SPLASH, SPLASH_BAR = ROOT / "crates" / "app" / "icons" / "setup.png", "#d9007f"


NOTES = ROOT / "dist" / "release-notes.md"


def notes(ver: str) -> Path:
    """What an installed copy shows in «Що нового» before it updates."""
    NOTES.parent.mkdir(parents=True, exist_ok=True)
    with open(NOTES, "w", encoding="utf-8", newline="\n") as f:
        f.write(changelog_files.notes(ver))
    return NOTES


def pack(stage: Path, out: Path, ver: str, app_id: str, shortcuts: bool) -> None:
    cmd = ["dotnet", "vpk", "pack", "--skip-updates", "--yes", "--releaseNotes", notes(ver),
           "--runtime", "win-x64", "--packId", app_id, "--packVersion", ver, "--packDir", stage, "--mainExe", "movo.exe",
           "--packTitle", TITLE, "--packAuthors", PUBLISHER, "--icon", ICON, "--outputDir", out,
           "--splashImage", SPLASH, "--splashProgressColor", SPLASH_BAR,
           "--shortcuts", "StartMenuRoot" if shortcuts else ""]
    env = {**os.environ, "DOTNET_CLI_TELEMETRY_OPTOUT": "1", "DOTNET_NOLOGO": "1"}
    print("$", " ".join(map(str, cmd)), flush=True)
    subprocess.run(list(map(str, cmd)), check=True, cwd=ROOT, env=env)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--from", dest="stage", type=Path, default=ROOT / "dist" / f"movo-{version()}")
    p.add_argument("--version", default=None, help="default: crates/app/Cargo.toml")
    p.add_argument("--out", type=Path, default=ROOT / "dist" / "releases")
    p.add_argument("--id", default=APP_ID)
    p.add_argument("--no-shortcuts", action="store_true")
    a = p.parse_args()
    stage = a.stage.resolve()
    if not (stage / "movo.exe").is_file():
        sys.exit(f"no portable folder at {stage}: run tools/make_portable.py first")
    out = a.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    pack(stage, out, a.version or version(), a.id, not a.no_shortcuts)
    for f in sorted(out.iterdir()):
        print(f"  {f.name}  {f.stat().st_size / 2**20:.1f} MB")


if __name__ == "__main__":
    main()
