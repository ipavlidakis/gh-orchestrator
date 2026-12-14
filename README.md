# GHOrchestrator

GHOrchestrator is a Tuist-managed macOS 15+ menu-bar app for tracking GitHub pull requests and reviewing conversations and code diffs in a native window.

[Product website](https://ipavlidakis.github.io/gh-orchestrator/) · [Website preview and publishing instructions](docs/README.md)

It signs in with GitHub OAuth device flow, stores the resulting session in Keychain, fetches pull request and Actions data directly from the GitHub GraphQL and REST APIs, and keeps the SwiftUI app target thin by pushing transport, parsing, mapping, and storage into a local Swift package.

## Install with Homebrew

Requires macOS 15 or later. The release supports Apple Silicon and Intel Macs.

```bash
brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git
brew install --cask ipavlidakis/gh-orchestrator/gh-orchestrator
```

Launch GHOrchestrator from Applications and sign in with GitHub. Your authored and
review-requested PRs appear automatically. Choose **In App** as the pull request
destination in General Settings to use the native viewer.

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

- Menu-bar-first macOS app built with `MenuBarExtra`, so your open PRs stay one click away.
- Switch between `Authored by me` and `Needs my review` across all accessible repositories, without registering them first.
- Focus one discovered repository or keep an all-repositories view.
- Group pull requests by repository and sort them by recent activity.
- Expand pull requests inline to inspect unresolved review comments, GitHub Actions workflow runs, jobs, and per-step duration details.
- Re-run failed GitHub Actions jobs directly from the dashboard when GitHub exposes rerun permissions.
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
- Keychain-backed credential storage on the local Mac.
- Direct GitHub GraphQL and REST integration with no third-party dependencies.
- Actionable signed-out, not-configured, auth-failure, and API-failure states in the UI.

### Settings, notifications, and maintenance

- Native macOS Settings window with panes for General, GitHub, Insights, Notifications, and Requests.
- Search GitHub repositories from the Notifications and Insights toolbars. Configured repositories and their local preferences stay visible without searching.
- Per-repository local notifications with trigger toggles plus optional workflow and job filters.
- Native macOS alerts when PR-attached workflow jobs finish, whether they succeed or fail. Customize the repositories, events, workflows and jobs that notify you in Settings → Notifications.
- Live Actions insights charts in Settings for a selected repository, workflow, job, and time period.
- Request quota visibility for recent GitHub calls and per-resource rate-limit headers.
- Adjustable polling interval plus GraphQL dashboard limit controls.
- Start-at-login, optional Dock icon hiding, and GitHub Release-based software update checks/install flow.

## Screenshots

Rendered from the current app views with demo data and the flat Settings appearance
used on macOS 15 or when Reduce Transparency is enabled. macOS 26 and later also
support Liquid Glass in Settings.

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
  <tr>
    <td align="center" valign="top" colspan="2">
      <img src="docs/screenshots/settings-insights.png" alt="Actions insights settings" width="520"><br>
      <strong>Actions insights</strong><br>
      Repository search, saved selections, summary metrics, and trend charts.
    </td>
  </tr>
</table>

## Architecture

### App target

- SwiftUI scenes, menu-bar UI, and Settings UI
- Polling lifecycle and refresh coordination
- Browser launch for GitHub device-flow approval
- Top-level app commands and Dock icon behavior

### Local package

- OAuth device-code request and token polling helpers
- Keychain-backed credential storage
- GitHub GraphQL and REST transport
- DTO decoding, mapping, aggregation, and fixtures
- Unit tests for core behavior

## Repository Layout

```text
App/                            SwiftUI app target
Casks/                          Homebrew cask for the published macOS release
Packages/GHOrchestratorCore/    App models, Keychain storage, aggregation, and notification rules
Packages/GitHubCore/            Standalone Swift package for GitHub operations
Tests/GHOrchestratorTests/      App-target unit tests
Config/                         Local example config files
script/                         Run and release helper scripts
PLAN.md                         Shared execution plan and task history
PLAN-menu-bar.md                Feature-specific plan for menu commands
RELEASING.md                    Signed/notarized DMG release workflow
```

## Build from Source

1. Install Xcode and Tuist.
2. Copy `Config/GitHubOAuth.local.example.json` to `Config/GitHubOAuth.local.json`.
3. Add your GitHub OAuth app `clientID` and make sure device flow is enabled for that OAuth app.
4. Generate the workspace:

```bash
tuist generate --no-open
```

5. Build and launch the app:

```bash
./script/build_and_run.sh
```

6. Open Settings, add one or more observed repositories, then use the GitHub pane to sign in.

## Common Commands

Build, launch, and verify:

```bash
./script/build_and_run.sh
./script/build_and_run.sh --verify
```

Run package tests:

```bash
swift test --package-path Packages/GHOrchestratorCore
swift test --package-path Packages/GitHubCore
```

Run app tests:

```bash
xcodebuild test \
  -workspace GHOrchestrator.xcworkspace \
  -scheme GHOrchestrator \
  -destination 'platform=macOS' \
  -derivedDataPath DerivedData
```

## Additional Docs

- [GitHubCore Swift package](Packages/GitHubCore/README.md)
- Source builds: [BUILDING.md](BUILDING.md)
- Release workflow: [RELEASING.md](RELEASING.md)

## Notes

- Generated `.xcworkspace` and `.xcodeproj` files are gitignored. Re-run `tuist generate --no-open` after manifest changes.
- `Config/GitHubOAuth.local.json` and `Config/Release.local.json` are local, gitignored files.
- Source builds without a configured GitHub OAuth client ID intentionally stay in a not-configured state.
