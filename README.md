# GHOrchestrator

GHOrchestrator is a Tuist-managed macOS 15+ menu-bar app for tracking GitHub pull requests and reviewing conversations and code diffs in a native window.

[Product website](https://ipavlidakis.github.io/gh-orchestrator/) · [Website preview and publishing instructions](docs/README.md)

It signs in with GitHub OAuth device flow or the account of an installed GitHub CLI, and fetches pull request and Actions data through a signed Rust XPC service.

## Install with Homebrew

Requires macOS 15 or later. The release supports Apple Silicon and Intel Macs.

```bash
brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git
brew install --cask ipavlidakis/gh-orchestrator/gh-orchestrator
```

Launch GHOrchestrator from Applications and sign in with GitHub. Your authored and
review-requested PRs appear automatically. Choose **In App** under **Settings → General → Open pull requests** to use the native viewer.

To update through Homebrew:

```bash
brew update
brew upgrade --cask --greedy ipavlidakis/gh-orchestrator/gh-orchestrator
```

`--greedy` includes apps with their own update support. You can also use the
app's **Check for Updates** action.

To uninstall:

```bash
brew uninstall --cask ipavlidakis/gh-orchestrator/gh-orchestrator
```

Uninstalling preserves your settings and GitHub session in Keychain.

## Features

### Menu-bar dashboard

- Open the dashboard from the macOS menu bar.
- Switch between `Authored by me` and `Needs my review` across all accessible repositories, without registering them first.
- Focus one discovered repository or keep an all-repositories view.
- Group pull requests by repository and sort them by recent activity.
- Expand checks inline to inspect GitHub Actions workflows and jobs. Open review comments from the pull request row.
- Read failed-job summaries and available failure context in the app. Open GitHub to view full logs or rerun jobs when your permissions allow.
- Keep the last successful dashboard snapshot visible when a refresh fails, with an inline stale-data warning banner.

### Native pull request viewer

- Switch between Conversation and Files changed in one native macOS window.
- Read descriptions, reviews and checks; reply to threads and jump from a comment to its code.
- Browse a folder tree, search file names and filter by extension.
- Review unified or split code diffs, with line wrapping and collapsible file sections.
- Add comments to a line or range; delete your own comments from either view.
- Sync viewed files with GitHub and keep the file tree in step as you scroll.
- Load paginated files in the background when the window opens, with virtualized diff rendering.

### GitHub auth and data access

- GitHub OAuth device flow login for source builds and distributed builds.
- Optional sign-in with the github.com account of an installed GitHub CLI (`gh` 2.17 or later). Use it when an organization restricts OAuth apps.
- Keychain-backed storage for the OAuth session. The GitHub CLI token stays in memory.
- Direct GitHub GraphQL and REST integration.
- Actionable signed-out, not-configured, auth-failure, and API-failure states in the UI.

### Settings, notifications, and maintenance

- Native macOS Settings window with panes for General, GitHub, Notifications, and Diagnostics.
- Search GitHub repositories from the Notifications pane. Configured repositories and their local preferences stay visible without searching.
- Per-repository local notifications with trigger toggles plus optional workflow and job filters.
- Native macOS alerts when PR-attached workflow jobs finish, whether they succeed or fail. Customize the repositories, events, workflows and jobs that notify you in Settings → Notifications.
- Actions Insights charts are deferred. Previously saved Insights settings are preserved.
- Request quota visibility for recent GitHub calls and per-resource rate-limit headers.
- Adjustable polling interval plus GraphQL dashboard limit controls.
- Start-at-login, optional Dock icon hiding, and GitHub Release-based software update checks/install flow.

## Screenshots

Screenshots from the previous SwiftUI app use fictional pull requests and repositories.

### Conversation

![Native pull request conversation with description, reviews, checks and merge status](docs/screenshots/pr-viewer-conversation.png)

### Files changed

![Native file tree and Swift diff with inline comments and GitHub-synchronized viewed state](docs/screenshots/pr-viewer-files.png)

<table>
  <tr>
    <td align="center" valign="top">
      <img src="docs/screenshots/dashboard-overview.png" alt="Dashboard overview" width="360"><br>
      <strong>Dashboard overview</strong><br>
      Authored/review-requested categories, repository focus, and grouped pull requests.
    </td>
    <td align="center" valign="top">
      <img src="docs/screenshots/dashboard-pr-details.png" alt="Expanded pull request details" width="360"><br>
      <strong>Expanded PR details</strong><br>
      Actions workflows, jobs, failures, and step counts inline.
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <img src="docs/screenshots/dashboard-comments.png" alt="Expanded unresolved review comments" width="360"><br>
      <strong>Expanded review comments</strong><br>
      Unresolved thread context without leaving the menu bar.
    </td>
    <td align="center" valign="top">
      <img src="docs/screenshots/settings-notifications.png" alt="Notifications settings" width="360"><br>
      <strong>Notifications settings</strong><br>
      Repository search and saved notification rules with selected workflow/job filters.
    </td>
  </tr>
</table>

## Architecture

The Rust frontend uses GPUI for the dashboard, Settings, and pull request windows.
The signed Rust backend runs in a bundled XPC helper and handles authenticated
GitHub requests. Swift adapters connect the app to macOS services such as Keychain,
WebKit, browser launch, and notifications.

## Repository Layout

```text
Applications/macOS/GHOrchestrator/  macOS entry point and Rust frontend adapter
Packages/PlatformComposition/      Rust app composition and GPUI shell
Packages/Features/                 Rust feature state and UI
Packages/Cores/Backend-macOS/       Rust GitHub runtime
App/                               Swift platform adapters and reference app code
XPC/                               Bundled service and typed bridge
docs/                              Product website
Casks/                             Homebrew cask
```

## Build from Source

Follow the [source build guide](BUILDING.md) to configure OAuth, build the Rust
bridge archive, and generate the workspace. Authenticated requests require the
app and helper to be signed for the configured team. The guide also covers
first launch and the separate production and Swift reference verification lanes.

## Additional Docs

- [GitHubCore Swift package](Packages/GitHubCore/README.md)
- Source builds: [BUILDING.md](BUILDING.md)
- Release workflow: [RELEASING.md](RELEASING.md)

## Notes

- Generated `.xcworkspace` and `.xcodeproj` files are gitignored. Re-run `tuist generate --no-open` after manifest changes.
- `Config/GitHubOAuth.local.json` and `Config/Release.local.json` are local, gitignored files.
- Source builds without a configured GitHub OAuth client ID have no OAuth sign-in. They can use the GitHub CLI account.
