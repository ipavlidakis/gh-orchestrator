# Recover GHOrchestrator after an update

If GHOrchestrator did not reopen, start it from its usual Applications folder. The updater keeps the previous signed app in a folder named `GHOrchestrator Recovery <identifier>` beside the installed app.

To restore the previous copy, quit GHOrchestrator. In Finder, move the current app to a different folder, then move the app from the matching recovery folder back to the original location. Open it from that location. Keep a working copy until you have confirmed it starts and restores your settings.

You can also download the signed [GHOrchestrator 0.7.0 release](https://github.com/ipavlidakis/gh-orchestrator/releases/tag/0.7.0) and its matching checksum. The published macOS disk image for build 58 has SHA-256 `219fa639437945dbac639da70da5bd3e7a9c4966c3f332b6f58462e59b8a6b47`. Quit the app, verify the disk image against the checksum, and use Finder to copy the signed app back to the original Applications location. The settings file and GitHub session belong to the existing app identity.
