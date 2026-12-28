# Recover GHOrchestrator after an update

If GHOrchestrator did not reopen, start it from its usual Applications folder. The updater keeps the previous signed app in a folder named `GHOrchestrator Recovery <identifier>` beside the installed app.

The updater keeps only the most recent copy. After it has replaced the app and started the relaunch step, it removes older recovery folders. A failed or cancelled update removes no recovery copy. The updater leaves a recovery folder in place if:

- it contains anything other than `GHOrchestrator.app`,
- an app is running from it,
- its app is newer than the version that was replaced, because another update can be in preparation, or
- macOS does not allow the removal.

To keep an older copy, move it out of its recovery folder or put another file beside it.

To restore the previous copy, quit GHOrchestrator. In Finder, move the current app to a different folder, then move the app from the matching recovery folder back to the original location. Open it from that location. Keep a working copy until you have confirmed it starts and restores your settings.

You can also download the signed [GHOrchestrator 0.7.0 release](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.7.0) and its matching checksum. The published macOS disk image for build 58 has SHA-256 `219fa639437945dbac639da70da5bd3e7a9c4966c3f332b6f58462e59b8a6b47`. Quit the app, verify the disk image against the checksum, and use Finder to copy the signed app back to the original Applications location. The settings file and GitHub session belong to the existing app identity.
