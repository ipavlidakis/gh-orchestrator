# GHOrchestrator

Your GitHub pull requests in the macOS menu bar, or in the system tray on Windows and Linux.

[Website](https://ipavlidakis.github.io/gh-orchestrator/) · [Latest release](https://github.com/ipavlidakis/gh-orchestrator/releases/latest)

![Files changed of a pull request with a file tree, a code diff and a review comment](docs/assets/mac-viewer-files.webp)

## What it does

- Lists the pull requests you wrote and the ones that wait for your review.
- Shows checks, GitHub Actions jobs and why a job failed.
- Opens a pull request in its own window: conversation, checks and files changed.
- Shows the pictures in descriptions and comments.
- Comments, replies, reacts, reviews with line comments and sets labels and reviewers.
- Merges or sets auto-merge from the status card, closes or converts to draft.
- Notifies you when a workflow job or another event you chose happens.

## Install

Windows and Linux are a **preview**, for x86_64. In the preview, videos open in
the browser, text fields have no spelling check and the app does not update itself.

**macOS 15 or later** (Apple Silicon and Intel), with [Homebrew](https://brew.sh):

```bash
brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git
brew install gh ipavlidakis/gh-orchestrator/gh-orchestrator
```

**Windows**, with [Scoop](https://scoop.sh):

```powershell
scoop bucket add ipavlidakis https://github.com/ipavlidakis/scoop-bucket
scoop install ipavlidakis/gh-orchestrator
```

The Windows app is not signed. If you download the `.zip` instead, Windows shows
"Windows protected your PC": select **More info**, then **Run anyway**.

**Linux** (Ubuntu 24.04 or later, with Vulkan), with Homebrew:

```bash
brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git
brew install --cask ipavlidakis/gh-orchestrator/gh-orchestrator-linux
```

The [latest release](https://github.com/ipavlidakis/gh-orchestrator/releases/latest)
also has a `.dmg`, a Windows `.zip`, a `.deb` and a Linux archive.
See [install, update, remove and known limits](docs/install.md).

## Sign in

The app uses the github.com account of [GitHub CLI](https://cli.github.com)
(`gh` 2.17 or later). Sign in once:

```bash
gh auth login
```

The app keeps the token in memory only and does not save it.

To open pull requests in the app and not in the browser, choose **In App** under
**Settings → General → Open pull requests**.

## More

- [Build from source](BUILDING.md)
- [Architecture](ARCHITECTURE.md)
- [Design guide](DESIGN.md) and [UI patterns](UI_PATTERNS.md)
- [Releases](RELEASING.md)
- [Website](docs/README.md)
