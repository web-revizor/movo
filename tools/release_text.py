"""Text of a GitHub release: the version's section of CHANGELOG.md above the download notes (.github/release-notes.md).

    python tools/release_text.py [--version 1.2.6] [--out dist/github-release.md]

The version defaults to the one in crates/app/Cargo.toml. Fails when the changelog has no section for it.
The release workflow runs it before the build; `gh release edit v<version> --notes-file <out>` sets it on a release
that is already out.
"""
import argparse
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from make_portable import ROOT, version  # noqa: E402

REPO = "https://github.com/web-revizor/movo"


def section(changelog: str, ver: str) -> str:
    """The version's items, without its own heading."""
    m = re.search(rf"^## {re.escape(ver)} .*?\n(.*?)(?=^## |\Z)", changelog, re.M | re.S)
    if not m or not m.group(1).strip():
        sys.exit(f"CHANGELOG.md has no section for {ver}")
    return m.group(1).strip()


def text(ver: str) -> str:
    changes = section((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), ver)
    download = (ROOT / ".github" / "release-notes.md").read_text(encoding="utf-8").strip()
    download = download.replace("**Download**", "### Download", 1)
    uk = f"[Що нового українською]({REPO}/blob/main/CHANGELOG.uk.md)"
    return f"{changes}\n\n{uk}\n\n{download}\n"


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--version", default=None, help="default: crates/app/Cargo.toml")
    p.add_argument("--out", type=Path, default=ROOT / "dist" / "github-release.md")
    a = p.parse_args()
    body = text(a.version or version())
    a.out.parent.mkdir(parents=True, exist_ok=True)
    with open(a.out, "w", encoding="utf-8", newline="\n") as f:
        f.write(body)
    print(a.out)


if __name__ == "__main__":
    main()
