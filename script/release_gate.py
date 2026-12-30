#!/usr/bin/env python3
"""Refuse a portable release without its macOS release.

  gh api --paginate --slurp repos/<owner>/<name>/releases | release_gate.py <tag>

A release without the disk image must never get other files: an installed macOS
app reads each asset of the latest release.
"""

import json
import sys


def refusal(releases, tag):
    """Returns why the tag cannot take the files, or None."""
    release = next((r for r in releases if r["tag_name"] == tag), None)
    if release is None:
        return f"there is no release for the tag {tag}"
    disk_image = f"GHOrchestrator-{tag}.dmg"
    if not any(asset["name"] == disk_image for asset in release["assets"]):
        return f"the release {tag} has no {disk_image}"
    return None


if __name__ == "__main__":
    pages = json.load(sys.stdin)
    if reason := refusal([release for page in pages for release in page], sys.argv[1]):
        sys.exit(f"release_gate: {reason}")
