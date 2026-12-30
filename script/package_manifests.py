#!/usr/bin/env python3
"""Fill a package manager template from a tag and the release checksum file."""

import argparse
from pathlib import Path
import re

PACKAGING = Path(__file__).resolve().parents[1] / "packaging"
DOWNLOADS = "https://github.com/ipavlidakis/gh-orchestrator/releases/download/"
# Template and the release file that its hash is for.
KINDS = {
    "cask": ("homebrew/gh-orchestrator-linux.rb", "GHOrchestrator-{}-linux-x86_64.tar.gz"),
    "scoop": ("scoop/gh-orchestrator.json", "GHOrchestrator-{}-windows-x86_64.zip"),
}


def render(kind, tag, checksums, downloads=DOWNLOADS):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError("The tag is not a version")
    template, name = KINDS[kind]
    name = name.format(tag)
    found = re.findall(rf"^([0-9a-f]{{64}})  {re.escape(name)}$", checksums, re.MULTILINE)
    if len(found) != 1:
        raise ValueError(f"Expected one checksum of {name}")
    content = (PACKAGING / template).read_text(encoding="utf-8")
    return content.replace("@VERSION@", tag).replace("@SHA256@", found[0]).replace(DOWNLOADS, downloads)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("kind", choices=KINDS)
    parser.add_argument("tag")
    parser.add_argument("checksums", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--downloads", default=DOWNLOADS, help="other address of the files, for a test")
    args = parser.parse_args()
    content = render(args.kind, args.tag, args.checksums.read_text(encoding="utf-8"), args.downloads)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(content, encoding="utf-8", newline="\n")
