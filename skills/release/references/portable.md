# Linux and Windows files

`.github/workflows/portable-release.yml` adds the files to the release that
`script/release_dmg.sh` made. It creates no release or tag and changes no state.

The owner does these steps in order:

1. Make the draft release with `script/release_dmg.sh` from a detached checkout
   of the commit (`git switch --detach <commit>`), so that the draft names that
   commit. On a branch the draft names the branch, and the workflow refuses it
   until its target is set to the commit.
2. Run **Portable release** with `tag`, `sha` and `dry_run` on. Download the
   `release-files` artifact and look at it.
3. Run it again with `dry_run` off. It refuses a release without
   `GHOrchestrator-<tag>.dmg`, or a `sha` that is not the commit of the tag or of
   the draft, and never replaces a file.
4. Look at the assets, then publish.

If the workflow fails, the draft holds the macOS files only and can be published.
The workflow can also run after publication.

The start check judges the picture on Ubuntu 24.04 only. On Ubuntu 22.04 and
Debian 12 the software Vulkan driver cannot draw the window. Do not name them as
supported until a person has seen the app draw on a real GPU there.

No Linux or Windows file name may end in `.dmg` or `.sha256.txt`: an installed
macOS app would take it for its own.
