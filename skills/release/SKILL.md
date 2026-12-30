---
name: release
description: Prepare or verify a GHOrchestrator Developer ID DMG, GitHub Release, or Homebrew cask update.
---

# Release

Read the [shared workflow](../common.md) [DMG delivery](references/delivery.md) and, for Linux and Windows, [the portable files](references/portable.md).

1. Establish the exact source SHA, version, build number, destination, and authorized release state. Check local signing and notarization setup without exposing credentials.
2. Verify the affected tests at that revision. Build with the repository's packaging script and keep the signed DMG and its checksum together.
3. Before any authorized upload, verify the artifact identity, signature, staple, architectures, and version. Check the existing remote tag, release, and asset state before retrying an interrupted operation.
4. For a published stable release, verify the downloaded assets and the Homebrew workflow result against the same version and checksum. Report the source SHA, release URL when applicable, artifact identity, and any unverified distribution checks.

Release preparation, draft upload, stable publication, and installing an update are distinct actions. Follow the scope the user authorized for this run.
