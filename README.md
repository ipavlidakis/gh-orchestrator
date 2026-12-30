# GHOrchestrator

GHOrchestrator is a Tuist-managed macOS 15+ menu-bar app for tracking GitHub pull requests and reviewing conversations and code diffs in a native window.

[Product website](https://ipavlidakis.github.io/gh-orchestrator/) · [Website preview and publishing instructions](docs/README.md)

It uses the github.com account of your installed GitHub CLI, and fetches pull request and Actions data through a signed Rust XPC service.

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

Uninstalling preserves your app settings. You stay signed in to GitHub CLI.

## Install on Linux and Windows

**Not available yet.** These commands work after the first Linux and Windows
release is published. Both are previews for x86_64.

Linux (Ubuntu 24.04 or later, with Vulkan), with Homebrew:

```bash
brew tap ipavlidakis/gh-orchestrator https://github.com/ipavlidakis/gh-orchestrator.git
brew install --cask ipavlidakis/gh-orchestrator/gh-orchestrator-linux
```

Homebrew installs `gh`. The system must supply a Vulkan driver, fonts,
`xdg-utils` and the libraries that the install message lists.

Known limit: on an X11 session without a working GPU driver and with an old Mesa
(seen with 22.3 on Debian 12, for example in a virtual machine), the windows can
stay black. Start the app with `VK_LOADER_DRIVERS_DISABLE='*lvp*'` to draw with
OpenGL. Do not set it on Wayland: there the windows did not open with it.

Windows, with [Scoop](https://scoop.sh):

```powershell
scoop bucket add ipavlidakis https://github.com/ipavlidakis/scoop-bucket
scoop install ipavlidakis/gh-orchestrator
```

Scoop installs `gh`. The build is not signed.

Then sign in with `gh auth login`. To upgrade, use
`brew upgrade --cask gh-orchestrator-linux` or
`scoop update gh-orchestrator`; on Windows, quit the app first. Uninstalling
also turns off "Start at login" of that install and keeps your settings.

To remove the Windows `.zip` without Scoop, turn off "Start at login", quit the
app and delete its folder. Notifications leave one registry key, which you can
delete:
`HKCU\Software\Classes\AppUserModelId\com.ipavlidakis.GHOrchestrator`.

## Features

### Menu-bar dashboard

- Open the dashboard from the macOS menu bar.
- Switch between `Authored by me` and `Needs my review` across all accessible repositories, without registering them first.
- Focus one discovered repository or keep an all-repositories view.
- Group pull requests by repository and sort them by recent activity.
- Expand checks inline to inspect GitHub Actions workflows and jobs. Open review comments from the pull request row.
- Read failed-job summaries and available failure context in the app. Open GitHub to view full logs or rerun jobs when your permissions allow.
- See the last successful refresh time in the dashboard footer.
- Keep the last successful dashboard snapshot visible when a refresh fails, with an inline stale-data warning banner.
- Keep viewing accessible pull requests when GitHub restricts access to some results. A toolbar warning explains the restriction.

### Native pull request viewer

- Switch between Conversation and Files changed in one native macOS window.
- Read descriptions, reviews and checks; reply to threads and jump from a comment to its code.
- Browse a folder tree, search file names and filter by extension.
- Review unified or split code diffs, with collapsible file sections.
- Add comments to a line or range; delete your own comments from either view.
- Sync viewed files with GitHub and keep the file tree in step as you scroll.
- Load paginated files in the background when the window opens, with virtualized diff rendering.

### GitHub auth and data access

- Automatic sign-in with the github.com account of an installed GitHub CLI (`gh` 2.17 or later). Run `gh auth login` once.
- The app keeps the GitHub CLI token in memory only and does not save it.
- Direct GitHub GraphQL and REST integration.
- Actionable signed-out, missing or outdated GitHub CLI, auth-failure, and API-failure states in the UI.

### Settings, notifications, and maintenance

- Native macOS Settings window with panes for General, GitHub, Notifications, and Diagnostics.
- Search GitHub repositories from the Notifications pane or enter `owner/name` to add one directly. Configured repositories and their local preferences stay visible without searching.
- Per-repository local notifications with trigger toggles plus optional workflow and job filters.
- Native macOS alerts when PR-attached workflow jobs finish, whether they succeed or fail. Customize the repositories, events, workflows and jobs that notify you in Settings → Notifications.
- Actions Insights charts are deferred. Previously saved Insights settings are preserved.
- Request quota visibility for recent GitHub calls and per-resource rate-limit headers.
- Adjustable polling interval plus GraphQL dashboard limit controls.
- Start-at-login, optional Dock icon hiding, and GitHub Release-based software update checks/install flow.

## Screenshots

The Rust app captures use fictional pull requests and repositories. The [reference gallery](Design/GPUIRedesign/README.md) includes light and dark screenshots for each surface.

### Conversation

![Pull request conversation with activity, reviews, threads and check status](Design/GPUIRedesign/viewer-conversation.png)

### Files changed

![File tree and Swift diff with an inline review comment and Viewed controls](Design/GPUIRedesign/viewer-files.png)

<table>
  <tr>
    <td align="center" valign="top">
      <img src="Design/GPUIRedesign/dashboard.png" alt="Dashboard overview" width="360"><br>
      Dashboard overview
    </td>
    <td align="center" valign="top">
      <img src="Design/GPUIRedesign/dashboard-expanded.png" alt="Dashboard with expanded check details" width="360"><br>
      Expanded check details
    </td>
  </tr>
  <tr>
    <td align="center" valign="top">
      <img src="Design/GPUIRedesign/settings-notifications.png" alt="Notification rules for a selected repository" width="360"><br>
      Notification settings
    </td>
    <td align="center" valign="top">
      <img src="Design/GPUIRedesign/viewer-checks.png" alt="Pull request checks with a status summary" width="360"><br>
      Pull request checks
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
Packages/Cores/Backend-macOS/       Rust frontend adapter for the typed backend bridge
Packages/RustGitHubCore/            Rust GitHub operations and response policy
App/                               Swift platform adapters and reference app code
XPC/                               Bundled service and Rust runtime bridge
docs/                              Product website
Casks/                             Homebrew cask
```

## Build from Source

Follow the [source build guide](BUILDING.md) to build the Rust bridge
archive and generate the workspace. Authenticated requests require the
app and helper to be signed for the configured team. The guide also covers
first launch and the separate production and Swift reference verification lanes.

## Additional Docs

- [Architecture and package rules](ARCHITECTURE.md)
- [Design guide](DESIGN.md) and [UI patterns](UI_PATTERNS.md)
- [GitHubCore Swift package](Packages/GitHubCore/README.md)
- Source builds: [BUILDING.md](BUILDING.md)
- Release workflow: [RELEASING.md](RELEASING.md)

## Notes

- Generated `.xcworkspace` and `.xcodeproj` files are gitignored. Re-run `tuist generate --no-open` after manifest changes.
- `Config/Release.local.json` is a local, gitignored file.
