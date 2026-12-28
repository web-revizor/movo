"""The parts of UI Kit the settings window is made of: copies in crates/settings-window/ui/kit, never edited here.

python -X utf8 tools/kit_slint.py <the kit's folder> [--at <commit>]   brings them from the kit's git (HEAD without --at)
python -X utf8 tools/kit_slint.py --check                              says which copy was changed here; exit code 1 then

Bringing writes the files, each with a note of where it is from, and kit.json (the kit's commit, the files' hashes). A
build and --check need nothing of the kit. A fault of a part is mended in the kit and brought again.
"""
import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

FOLDER = Path(__file__).resolve().parent.parent / "crates" / "settings-window" / "ui" / "kit"
LIST = FOLDER / "kit.json"
FILES = ["theme", "base", "menu", "controls", "actions", "fields", "panels", "player"]
# nothing of a person's computer may come along
PRIVATE = re.compile(r"\b[A-Za-z]:[\\/]|/Users/|/home/|\\Users\\|[\w.+-]+@[\w-]+\.\w+")
IMPORT = re.compile(r'from\s+"([^"]+)"')


def note(commit: str) -> str:
    return (f"// A copy from UI Kit by Web Revizor, commit {commit}; here under Movo's licence, GPL-3.0-or-later.\n"
            "// Not edited here: tools/kit_slint.py brings it and checks it.\n\n")


def digest(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def bring(kit: Path, at: str) -> None:
    def git(*args: str) -> str:
        return subprocess.run(["git", "-C", str(kit), *args], capture_output=True, check=True, encoding="utf-8").stdout
    commit = git("rev-parse", "--short=10", at).strip()
    texts = {f"{f}.slint": note(commit) + git("show", f"{commit}:slint/{f}.slint").replace("\r\n", "\n") for f in FILES}
    wrong = [f"{name}: imports {i}, which is not brought" for name, t in texts.items() for i in IMPORT.findall(t) if i not in texts]
    wrong += [f"{name}: {line.strip()}" for name, t in texts.items() for line in t.splitlines() if PRIVATE.search(line)]
    if wrong:
        sys.exit("nothing brought:\n" + "\n".join(wrong))
    FOLDER.mkdir(exist_ok=True)
    for name, t in texts.items():
        (FOLDER / name).write_text(t, encoding="utf-8", newline="\n")
    LIST.write_text(json.dumps({"commit": commit, "files": {n: digest(t) for n, t in texts.items()}}, indent=2) + "\n",
                    encoding="utf-8", newline="\n")
    print(f"{len(texts)} files of {commit}")


def changed() -> list[str]:
    known = json.loads(LIST.read_text(encoding="utf-8"))["files"]
    there = {f.name: digest(f.read_bytes().decode().replace("\r\n", "\n")) for f in FOLDER.glob("*.slint")}
    return ([f"{n}: gone" for n in known if n not in there] + [f"{n}: not from the kit" for n in there if n not in known]
            + [f"{n}: changed here" for n in known if n in there and there[n] != known[n]])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("kit", nargs="?", type=Path)
    p.add_argument("--at", default="HEAD")
    p.add_argument("--check", action="store_true")
    a = p.parse_args()
    if a.check == bool(a.kit):
        p.error("the kit's folder, or --check")
    if a.kit:
        bring(a.kit, a.at)
    elif bad := changed():
        sys.exit("\n".join(bad))
    else:
        print("the copies are the kit's")
