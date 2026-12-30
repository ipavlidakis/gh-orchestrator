# Linux and Windows files

`.github/workflows/portable-release.yml` adds the files to the release that
`script/release_dmg.sh` made. It creates no release or tag and changes no state.

The owner does these steps in order:

1. Make the draft release with `script/release_dmg.sh`. Keep the commit that it
   built from: the release does not record it.
2. Run **Portable release** with `tag`, `sha` and `dry_run` on. Download the
   `release-files` artifact and look at it.
3. Run it again with `dry_run` off. It refuses a release without
   `GHOrchestrator-<tag>.dmg` and never replaces a file.
4. Look at the assets, then publish.

If the workflow fails, the draft holds the macOS files only and can be published.
The workflow can also run after publication.

No Linux or Windows file name may end in `.dmg` or `.sha256.txt`: an installed
macOS app would take it for its own.
