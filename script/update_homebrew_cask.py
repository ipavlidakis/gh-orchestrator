#!/usr/bin/env python3
"""Update the cask from the latest published release, verifying downloaded bytes."""

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
from urllib.parse import quote

import package_manifests


def github_json(endpoint):
    return json.loads(subprocess.check_output(["gh", "api", endpoint], text=True))


def latest_release(repository, tag):
    """The release of the tag, or None when no cask must change for it."""
    release = github_json(f"repos/{repository}/releases/tags/{quote(tag, safe='')}")
    if release["draft"] or release["prerelease"]:
        print(f"Skipping draft or prerelease {tag}.")
        return None
    latest = github_json(f"repos/{repository}/releases/latest")
    if release["id"] != latest["id"]:
        print(f"Skipping {tag}: latest stable release is {latest['tag_name']}.")
        return None
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError("Stable release tags must match the cask version, e.g. 0.5.3")
    return release


def is_older(tag, content):
    current = re.search(r'^  version "([0-9]+\.[0-9]+\.[0-9]+)"$', content, re.MULTILINE)
    if current is None:
        raise ValueError("Expected one numeric cask version")
    if tuple(map(int, tag.split("."))) < tuple(map(int, current[1].split("."))):
        print(f"Skipping {tag}: cask already has newer version {current[1]}.")
        return True
    return False


def download(repository, tag, names, directory):
    subprocess.run([
        "gh", "release", "download", tag, "--repo", repository,
        *(argument for name in names for argument in ("--pattern", name)), "--dir", directory,
    ], check=True)


def update_cask(repository, tag, cask_path):
    release = latest_release(repository, tag)
    if release is None:
        return

    content = cask_path.read_text(encoding="utf-8")
    if is_older(tag, content):
        return

    dmg_name = f"GHOrchestrator-{tag}.dmg"
    checksum_name = f"{dmg_name}.sha256.txt"
    with tempfile.TemporaryDirectory(prefix="ghorchestrator-homebrew-") as directory:
        download(repository, tag, [dmg_name, checksum_name], directory)
        checksum_fields = (Path(directory) / checksum_name).read_text(encoding="utf-8").split()
        if not checksum_fields:
            raise ValueError("Release checksum asset is empty")
        checksum = checksum_fields[0]
        digest = hashlib.sha256((Path(directory) / dmg_name).read_bytes()).hexdigest()
        if not re.fullmatch(r"[0-9a-f]{64}", checksum) or checksum != digest:
            raise ValueError("Downloaded DMG does not match the release checksum")

    # Recheck after downloading so a newer release cannot be overwritten by this run.
    if github_json(f"repos/{repository}/releases/latest")["id"] != release["id"]:
        print(f"Skipping {tag}: a newer stable release was published during verification.")
        return
    content, versions = re.subn(r'^  version "[^"]+"$', f'  version "{tag}"', content, flags=re.MULTILINE)
    content, hashes = re.subn(r'^  sha256 "[^"]+"$', f'  sha256 "{digest}"', content, flags=re.MULTILINE)
    if versions != 1 or hashes != 1:
        raise ValueError("Expected exactly one cask version and SHA-256")
    cask_path.write_text(content, encoding="utf-8")
    print(f"Verified Homebrew cask {tag}: SHA-256 {digest}")


def update_linux_cask(repository, tag, cask_path):
    """Updates the Linux cask. The owner makes it live by adding the file."""
    if not cask_path.exists():
        print("The Linux cask is not live.")
        return
    release = latest_release(repository, tag)
    if release is None or is_older(tag, cask_path.read_text(encoding="utf-8")):
        return
    archive = f"GHOrchestrator-{tag}-linux-x86_64.tar.gz"
    checksum_name = f"GHOrchestrator-{tag}-checksums.txt"
    missing = {archive, checksum_name} - {asset["name"] for asset in release["assets"]}
    if missing:
        print(f"Skipping the Linux cask: {tag} has no {', '.join(sorted(missing))} yet.")
        return
    with tempfile.TemporaryDirectory(prefix="ghorchestrator-homebrew-") as directory:
        download(repository, tag, [archive, checksum_name], directory)
        content = package_manifests.render("cask", tag, (Path(directory) / checksum_name).read_text(encoding="utf-8"))
        digest = hashlib.sha256((Path(directory) / archive).read_bytes()).hexdigest()
        if f'  sha256 "{digest}"\n' not in content:
            raise ValueError("Downloaded archive does not match the release checksum")
    if github_json(f"repos/{repository}/releases/latest")["id"] != release["id"]:
        print(f"Skipping {tag}: a newer stable release was published during verification.")
        return
    cask_path.write_text(content, encoding="utf-8")
    print(f"Verified Linux cask {tag}: SHA-256 {digest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--linux", action="store_true", help="update the Linux cask")
    args = parser.parse_args()
    casks = Path(__file__).resolve().parents[1] / "Casks"
    if args.linux:
        update_linux_cask(args.repo, args.tag, casks / "gh-orchestrator-linux.rb")
    else:
        update_cask(args.repo, args.tag, casks / "gh-orchestrator.rb")
