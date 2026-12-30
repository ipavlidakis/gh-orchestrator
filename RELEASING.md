# Releasing GHOrchestrator

This repo ships direct-download macOS releases as a signed, notarized, stapled `.dmg`
that can be attached to a GitHub Release.

## One-time prerequisites

1. Install a valid `Developer ID Application` certificate in your login keychain.
2. Store notary credentials in a local keychain profile. Example:

```bash
xcrun notarytool store-credentials GHOrchestratorNotary \
  --apple-id "you@example.com" \
  --team-id "TEAMID1234" \
  --password "app-specific-password"
```

## Local release config

Copy [Config/Release.local.example.json](/Users/ipavlidakis/workspace/gh-orchestrator/Config/Release.local.example.json) to `Config/Release.local.json` and fill in the values you want to use for releases. A starter local file is already present on this machine at [Config/Release.local.json](/Users/ipavlidakis/workspace/gh-orchestrator/Config/Release.local.json) and is gitignored.

The script loads `Config/Release.local.json` automatically for stable settings and secrets. You still provide `--version` and `--build` on each release command. CLI flags override file values. The script ignores the `githubOAuthClientID` key of an older file.

## Optional environment overrides

```bash
export APPLE_DEVELOPER_TEAM_ID="TEAMID1234"
export APPLE_DEVELOPER_ID_APPLICATION="Developer ID Application: Your Name (TEAMID1234)"
export APPLE_NOTARY_PROFILE="GHOrchestratorNotary"
```

For GitHub Release uploads, also set:

```bash
export GITHUB_TOKEN="github_pat_or_app_token"
```

## Build a signed, notarized DMG

```bash
./script/release_dmg.sh \
  --version 1.0.0 \
  --build 1
```

This reads `Config/Release.local.json` and writes artifacts under `build/release/<version>-<build>/`.

If you are using the Codex desktop app, the project environment now exposes a `Release` action that prompts for the same `version` and `build` values and then runs the same script.

## Upload to GitHub Releases

```bash
./script/release_dmg.sh \
  --version 1.0.0 \
  --build 1
```

If you do not pass them explicitly, the script derives:

- `tag` = `version`
- `releaseName` = `version`

Optional flags:

- `--config /absolute/path/to/release.json`
- `--draft`
- `--prerelease`
- `--release-notes-file /absolute/path/to/notes.md`
- `--repo owner/name`
- `--skip-notarization`
- `--dry-run`

## What the script does

1. Regenerates the Tuist workspace.
2. Archives the app with a Release configuration and Hardened Runtime enabled.
3. Builds a read-only `UDZO` DMG with the app plus an `/Applications` symlink.
4. Signs the DMG with the `Developer ID Application` identity.
5. Submits the DMG to Apple notarization, waits for completion, and staples the ticket.
6. Writes a SHA-256 checksum file.
7. Optionally creates a draft GitHub Release and uploads both assets. If a public release was requested (`draft: false`), publishes it only after both uploads succeed.
8. Publishing a stable release triggers the Homebrew workflow, which verifies the uploaded DMG checksum and commits the cask update to the default branch.

## Automatic Homebrew updates

This repository also serves as the Homebrew tap. `.github/workflows/homebrew.yml`
runs when a release is published, including when a draft is published later.
It downloads the final DMG and checksum asset, verifies their SHA-256 match,
updates `version` and `sha256` in `Casks/gh-orchestrator.rb`, and commits/pushes
the change to the default branch with the repository's `GITHUB_TOKEN`.
No separate tap or additional Actions secret is needed.

The example local config uses `draft: true`. After reviewing the uploaded draft,
publish it to trigger the automatic Homebrew update:

```bash
gh release edit 0.5.3 --repo ipavlidakis/gh-orchestrator --draft=false --latest
gh run list --repo ipavlidakis/gh-orchestrator --workflow homebrew.yml --limit 5
```

Replace `0.5.3` with the new version. Stable tags must match the numeric version
used by the cask's download URL, such as `0.5.3`. Drafts and prereleases are skipped;
only the latest stable release can update the cask, and older versions cannot
roll it back. A checksum mismatch fails the workflow before changing the cask.

If the workflow fails, fix the missing/incorrect assets or repository permission
error shown in its log, then rerun it in Actions or dispatch it for the same tag:

```bash
gh workflow run homebrew.yml --repo ipavlidakis/gh-orchestrator -f tag=0.5.3
```

Rerunning an already-current release verifies its assets without creating a
duplicate commit. Releases created by another Actions workflow using its
`GITHUB_TOKEN` do not trigger `release.published`; that workflow should explicitly
dispatch `homebrew.yml` after uploading and publishing its assets.

Users discover the update with `brew update`, then upgrade with
`brew upgrade --cask --greedy ipavlidakis/gh-orchestrator/gh-orchestrator`,
because the app also supports in-app updates.

## Linux and Windows files

Follow [the portable release steps](skills/release/references/portable.md) after
the macOS draft exists and before you publish it.

Add this text to the release notes:

> **Windows (preview, not signed).** The Windows build has no code signature yet.
> Windows shows "Windows protected your PC" on the first start. Select **More
> info**, then **Run anyway**. To check the download first, compare its SHA-256
> with `GHOrchestrator-<tag>-checksums.txt`:
> `Get-FileHash .\GHOrchestrator-<tag>-windows-x86_64.zip -Algorithm SHA256`.
> Unzip to a folder that you keep; "Start at login" stores that path. The app
> does not update itself; it shows a notice when a new version exists.
>
> **Linux (preview).** x86_64, Ubuntu 24.04 and later, with Vulkan. Ubuntu 22.04
> and Debian 12 are not supported yet. Only for a black window on a computer
> without a usable GPU, and only on X11 (never on Wayland): install `libegl1` and `libgl1-mesa-dri` and start the app
> with `VK_ICD_FILENAMES=/nonexistent`, which makes it draw with OpenGL.
> Install the Debian package with
> `sudo apt install ./gh-orchestrator_<tag>_amd64.deb`, or unpack the archive and
> read its `README.txt`. Requires `gh` (signed in) and `xdg-utils`. Check:
> `sha256sum -c --ignore-missing GHOrchestrator-<tag>-checksums.txt`.
>
> Both use the certificate roots that they carry and no proxy. A network with its
> own certificate authority is not supported yet.

## Package managers for Linux and Windows

Not live. Only the owner makes them public.

- Homebrew on Linux: the template is `packaging/homebrew/gh-orchestrator-linux.rb`.
  This repository is the tap, so a file in `Casks/` is public at once.
- Scoop on Windows: the template is `packaging/scoop/gh-orchestrator.json`. It
  needs a bucket, a new repository of the owner, for example `scoop-bucket`.

`.github/workflows/packages.yml` installs, upgrades and removes both on the
runners. It runs for a pull request that changes them, and by hand.

To go live, after a release has its Linux and Windows files:

```bash
tag=0.9.14
gh release download "$tag" --repo ipavlidakis/gh-orchestrator --pattern "GHOrchestrator-$tag-checksums.txt"
script/package_manifests.py cask "$tag" "GHOrchestrator-$tag-checksums.txt" Casks/gh-orchestrator-linux.rb
script/package_manifests.py scoop "$tag" "GHOrchestrator-$tag-checksums.txt" <bucket>/bucket/gh-orchestrator.json
```

Commit each file in its repository. Delete the checksum file.

After that, the updates need no work:

- `homebrew.yml` updates the Linux cask after the macOS cask, when the cask is in
  `Casks/` and the release has the archive and the checksum file. The portable
  release workflow starts it after it adds those files. A missing file skips the
  Linux cask only.
- The bucket updates its own manifest with `checkver` and `autoupdate`, for
  example with the scheduled workflow of
  [the Scoop bucket template](https://github.com/ScoopInstaller/BucketTemplate).
  This repository needs no token for it.

A change of a template reaches the Linux cask with the next release, and the
bucket only when you copy it there again.
