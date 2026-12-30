#!/usr/bin/env python3
"""Refuse a portable release without its macOS release.

  gh api --paginate --slurp repos/<owner>/<name>/releases | release_gate.py <tag> <commit> [<commit of the tag>]

A release without the disk image must never get other files: an installed macOS
app reads each asset of the latest release. The files must come from the commit
of that release: the commit of its tag, or for a draft without a tag the target
that the release names. A target that is a branch can move, so it is refused.
"""

import json
import re
import sys


def refusal(releases, tag, commit, tag_commit=""):
    """Returns why the tag cannot take the files, or None."""
    release = next((r for r in releases if r["tag_name"] == tag), None)
    if release is None:
        return f"there is no release for the tag {tag}"
    disk_image = f"GHOrchestrator-{tag}.dmg"
    if not any(asset["name"] == disk_image for asset in release["assets"]):
        return f"the release {tag} has no {disk_image}"
    expected = tag_commit or release["target_commitish"]
    if not re.fullmatch(r"[0-9a-f]{40}", expected):
        return (
            f"the draft {tag} names {expected!r} and not a commit, so its source is unknown;"
            " set its target to the commit that the macOS release was built from"
        )
    if commit != expected:
        return f"the release {tag} is from {expected}, not from {commit}"
    return None


if __name__ == "__main__":
    pages = json.load(sys.stdin)
    if reason := refusal([release for page in pages for release in page], *sys.argv[1:]):
        sys.exit(f"release_gate: {reason}")
