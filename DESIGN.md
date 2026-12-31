# GHOrchestrator design guide

The shipping macOS app uses GPUI for composition and AppKit for native controls and materials. The [GPUI design canvas](https://claude.ai/artifact/Veg5H26zoeisTs4rVq94mm) records the approved direction. Use the [running-app reference gallery](Design/GPUIRedesign/README.md) and [interaction patterns](UI_PATTERNS.md) for the components that implement it.

## Principles

- Keep the dashboard fast to scan. Use a single status symbol and a readable label for each outcome. Keep secondary metadata quiet.
- Follow the appearance of each window. Use native macOS 26+ Liquid Glass on the surfaces that have a platform adapter. Preserve control geometry, contrast and focus visibility on macOS 15 and when Reduce Transparency is enabled.
- Use native menus, editable fields, window controls and sheets where the platform owns the interaction. Route resulting actions through the feature host.
- Keep loading, empty, stale and denied states useful. Preserve valid data during refresh and state which action can recover from a failure.

## Tokens

[Palette](Packages/SharedUI/DesignSystemUI/src/palette.rs) resolves semantic colors by window appearance. Its `solid` flag selects opaque surfaces. Use the palette for text, borders, panels and status. Status color always accompanies a named state or symbol.

| Role | Light | Dark |
| --- | --- | --- |
| Background | `#F7F7F8` | `#232326` |
| Foreground | `#202026` | `#EEEEEF` |
| Secondary | `#5C5C63` | `#B4B3B8` |
| Border | `#DCDBE1` | `#53525A` |
| Card | `#FFFFFF` | `#2D2D31` |
| Brand accent | `#3B2F88` | `#B5A6FF` |
| Success | `#1A7F37` | `#56D364` |
| Danger | `#B4202B` | `#FF7B72` |
| Warning | `#8A4A00` | `#F0A050` |
| Sidebar tint | `#EAEAEE` | `#2C2C30` |
| Toolbar | `#FAFAFC` | `#28282B` |
| Document surface | `#F4F4F6` | `#1E1E20` |

### Type

Use the system face. [Typography tokens](Packages/SharedUI/DesignSystemUI/src/tokens.rs) set caption at 11 pt, compact metadata at 11.5 pt, metadata at 12 pt and body at 12.5 pt. Toolbar, section, page and display titles are 13, 14, 15 and 21 pt. Code and paths use a monospaced face where the viewer needs alignment.

### Shape and spacing

Start with the shared tokens in logical points. Use an 8 pt control gap, 14 pt toolbar inset, 20 pt content gap and 28 pt content inset. Control, button and Settings card radii are 6, 7 and 10 pt. The toolbar glass and window chrome use their scoped platform geometry.

### Icons

Use SF Symbol names through the [shared icon renderer](Packages/SharedUI/DesignSystemUI/src/icon.rs). macOS draws SF Symbols. Linux and Windows draw the [Octicons](Packages/SharedUI/DesignSystemUI/src/octicons.rs) that the same names map to. macOS also draws the Octicon for a name that is not an SF Symbol, such as `commit`. On all three systems a symbol takes a square of at least 16, so that it is as easy to see as the text beside it; a mark inside a badge or a checkbox takes 12. An Octicon fills its grid; an SF Symbol keeps its own shape at the size of the text and shrinks only when it is wider than the square. Use a symbol for a familiar action and provide its accessible name. The branch mark remains the app identity.

## Rust frontend cutover

The [package architecture](ARCHITECTURE.md) locates the active Rust view, state and platform adapter for each surface. AppKit owns native chrome, menus, fields, materials and sheets. GPUI owns layout, focus, control semantics and visible feature state. The signed Rust service owns authenticated GitHub traffic. [Release scope](PLAN-rust-frontend.md#stable-product-scope)

## Popover (menu bar dashboard)

The status item anchors the 440 pt [dashboard](Packages/Features/DashboardFeature/DashboardFeatureUI/src). The AppKit host positions it in logical points on the active display. Fit height to content up to 620 pt. Use a single virtualized list for repository and pull-request rows, with repository-keyed expansions. Escape and outside click dismiss the panel. Keep refresh on its own schedule so visibility changes leave the feed alone.

- The header leads with the 28 pt square app mark and its 28 pt category picker with the selected-category count. The categories are Authored by me, Needs my review and All open. The picker has its own native glass bezel where supported and a solid fallback. Repository filter, Sort and More share the trailing icon group. A focused repository tints Filter and adds a clear action below the header. A refresh shows a spinner before the trailing group and leaves the list in place. Repository filtering and sorting operate on local results.
- Each repository section shows its count and expands independently. Its chevron aligns with the leading edge of the section's card. PR rows follow GitHub's pull request list: state icon, title and label pills, then number, author, age, draft or review state and the check tally, with the comment count at the trailing edge. Conflicts appear only when present. The tally opens the pull request's checks. Rows do not expand.
- A successful partial listing updates the accessible rows. Its warning leads the trailing toolbar group and shows the full explanation on hover or keyboard activation. A failed refresh retains same-category rows and gives an actionable stale message with Retry. Selecting a different category clears results from the previous scope.
- The footer shows the last successful refresh time and summarizes open, failing and ready pull requests for the visible selection. It displays GraphQL quota when known.

### Reusable popover components

Use `mark`, `toolbar_pop_up_button`, `toolbar_icon_button`, `status_chip` and `disclosure` from [DesignSystemUI](Packages/SharedUI/DesignSystemUI). Use [NativeMenu](Packages/SharedUI/DesignSystemUI-macOS/NativeMenu.swift) through the menu port. Preserve focus when the menu returns.

## Menu bar glyph

The [platform adapter](Packages/Cores/Platform-macOS/FrontendPlatform.m) uses the generated `MenuBarIcon` as a template with the logical title GHOrchestrator. Use the branch mark consistently in the status item, dashboard and Settings.

## Settings window

[PlatformCompositionUI](Packages/PlatformComposition/PlatformCompositionUI/src/settings.rs) hosts an 820 × 620 pt Settings window. It opens from More or Command-comma. Keep native traffic lights, the logical window title and a 52 pt chrome row. The [native sidebar](Packages/SharedUI/DesignSystemUI-macOS/src/settings_sidebar.rs) uses a source list. The Rust [Settings feature](Packages/Features/SettingsFeature/SettingsFeatureUI/src/lib.rs) composes the scrolling pane.

- General contains startup, dashboard and pull request preferences. Use sentence case for section titles and group related controls.
- GitHub uses the same [account panel](Packages/Features/AccountFeature/AccountFeatureUI) as the dashboard. Show the login and Reconnect when connected, or the GitHub CLI failure, remedy and Try Again. The installed `gh` account is the sign-in source.
- Notifications combines repository search and per-repository rules. Keep job and workflow choices editable and resample permission when the user returns from System Settings. Linux and Windows draw the same rule editor. In place of the permission they show a Notifications group only when something stops the notices: toasts off (with a button to Windows Settings), no notification service, or more than 16 watched repositories.
- Diagnostics owns query limits, request history and a redacted report. It must remain usable without a GitHub login.

Use `form_group`, `form_row`, `setting_row` and the shared checkbox, toggle, segmented picker and stepper. Keep native editable/search fields in their existing host.

## PR viewer

The [viewer](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view) is 1180 × 820 pt initially with an 860 × 600 pt minimum. Browser is the fresh-install destination. In App opens separate PR windows with Conversation, Comments, Checks and Files changed, and a Merge status view, preserving each view’s reading position. Files changed opens at the first file of the diff that is neither folded nor viewed, until the person acts there; a link wins. The toolbar uses native traffic lights, a sidebar toggle, PR context, section selection with counts and, outside Files changed, the Merge status button. Comments and Merge status have no sidebar: the toggle keeps its place there, dimmed and outside the Tab order, with the tooltip "This section has no sidebar". At narrow widths the button shows only its state icon and the PR context shortens. The repository and number are a link that opens the pull request on GitHub. Show the diff settings and Review only in Files changed. A dot on that segment marks an unsent review in every section. On macOS the windows follow “Prefer tabs when opening documents” and share one native tab group, with the tab bar below the toolbar and above it in full screen; the dashboard and Settings never join it.
- **Refresh.** Command-R, or Refresh in the View menu, reloads every loaded section of the window. It works while a page, a text field or a sheet has the focus. It keeps drafts, the open picker and the open confirmation, and does nothing while a refresh runs. A progress indicator uses a reserved place before the trailing actions, so no item moves, and accessibility announces the start and the end. When a read fails, the earlier data stays, an error row shows and the end announcement says so. The toolbar has no refresh button. An error that needs a refresh names Command-R or has its own Retry.

- **Conversation.** Preserve PR summary and metadata, the continuous activity rail, collapsible reviews, comment actions, direct thread links and local reading anchors. The page follows GitHub's timeline: newest first, avatars inside card headers, approvals as header-only cards and commits as rail rows with a copyable SHA. Task list checkboxes save when the viewer can edit that text. The "…" menu of every comment, review and reply copies its GitHub link, and deletes it where the viewer may. The page header shows the title and number, a solid state pill in GitHub's colours, the commit count and the base and head branches with copy buttons. A viewer who can edit the title changes it in place. Linux and Windows use a pencil beside the title and a dialog with one field, which stays open until GitHub confirms. Keep the draft after a failure. The sidebar starts with an activity filter for commits, base changes and force pushes, and comments and reviews. Its counts come from the timeline. They leave out inline review replies, so do not call them all comments. A filter hides the other timeline rows, and View all activity returns to the earlier reading position. A jump to a hidden comment clears the filter. Use the established inspector for status, metadata and participants. Support reply, resolve or reopen and confirmed comment actions with explicit permissions and recoverable errors. The drawn view follows the CSS of the earlier web page. It takes `Palette` `link`, `code` and `rail` for links and branch chips, code boxes and status tiles; inline code has a 4 pt radius; a branch chip `radius::CONTROL` (6); the status card 12; its count stands beside the name from 660 pt; a table wraps to the card and scrolls only when its columns would be under 90 pt.
- **Editable metadata.** Show a gear only when the viewer has the rights to change that item, and show the value to everyone. Every gear opens the [shared picker](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/picker.rs) below its section title: a native search field, a list with check marks, Cancel and Apply. Up and Down move the highlight, Return selects, Command-Return applies and Escape cancels. A section change closes it. The focus returns to the gear. A spinner leads the gear while the change is sent. Keep a refused selection for the next opening. An uncertain change waits for Check on GitHub and is never sent again. When GitHub refuses a change because the values are old, load them again and tell the viewer.
- **Sidebar metadata.** The order follows GitHub: Activity, Reviewers, Assignees, Labels, Projects, Milestone, Development and participants. Each section is a heading with its gear, the content directly below it and one line after it. Only a project has a card. Changes, threads, checks and merge status have their own sections and no sidebar card. Assignees, Labels and Milestone send the full new set with the values the viewer saw. A set that did not load completely is read-only. Each project change is one write, and the remaining changes stop after a failure. A project and its Status share one outlined card, and Status has its own gear. Icons and names line up with the section title, and the highlight of a row reaches past it. Development is a read-only list of linked issues. When the GitHub token lacks a scope, show that message in its own section. The other sections continue to work.
- **Card rows.** Do not draw a line between the rows of one sidebar card, or above its buttons. The check rows in Checks and Merge status follow the same rule. Separate rows with even spacing and keep the card outline. Use at most one line between two groups. An action that belongs to a row sits below its title without a border, aligned with the title text.
- **Comments.** List the loaded review threads with file, line, author, excerpt, state and reply count. All, Unresolved and Mine select threads. The filter and sort menus narrow and order them. A thread without available comments stays listed, so the list matches the tab count. A count ends with a plus sign while more pages exist. A long file name truncates before the actions, and its tooltip has the full path. Selecting a thread opens it in Files changed, or in Conversation when its file is no longer in the diff. Reply and Resolve use the same single write as the other views.
- **Checks.** Reuse the same check state and results as the dashboard. Keep head status, failed-job details and links reachable when loading other data. The viewer can show the check summary in its trailing sidebar.
- **Merge status.** Files changed has no Merge status button; the status card in Conversation and the button in the other sections open it. The toolbar icon and tint show ready, blocked, conflicts, draft, merged, closed or checking. The view shows a check ring with result groups, failing open first, then only the reasons GitHub reports. A blocked or draft pull request also says when it has no conflicts. Offer only the merge methods the repository allows, and only to viewers with write access. Every merge or auto-merge change asks for confirmation and names the branches and the head commit. Skipping branch rules needs its own checkbox and confirmation title. An uncertain merge stays uncertain until GitHub reports it and is never sent again. A merge refused before it is sent says that nothing was sent. Conflicts and merge queues open GitHub.
- **Status card.** Conversation starts with one card below the title and branches. The top row has the state, one reason and one action. A draft with conflicts also has Ready for review beside Resolve conflicts, where the viewer may make that change; the two wrap below the text before they crowd it. Conflicts show a white cross on a solid danger circle, and the words merge conflicts in their reason link to the same page as the button. The action is the merge button with its method menu, Ready for review, Reopen, Disable auto-merge, or a route to GitHub. It uses the methods, choices, admission rule and confirmation of Merge status, and the state opens that view. Below it, three equal tiles show Checks, Comments and Approvals. Checks and Comments open their sections. Each tile names its main result in text, and its bar uses the colours of the check ring. An empty bar is hatched. When a tile did not load completely, its count ends with a plus sign, the rest of its bar is hatched, and it says More not loaded. After a failed read, a tile keeps its results and says Could not refresh. A failure that GitHub reports for an unloaded page colours that part. Never show a required number of approvals. The only lines are the outline, the row line and two tile dividers.
- **Files.** Pair the resizable file hierarchy with one virtualized diff that GPUI draws. The list heading shows the total added and deleted lines, and how many files match while the search or the extension filter hides files. Keep native search, the extension filter, file counters and the active file synchronized. File headers pin within their own section. Viewed and line-comment controls reflect confirmed state. Maintain context for old and new sides of a diff and preserve drafts if submission fails. The [native diff](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/native_diff.rs) offers a unified and a split layout. GPUI draws its comment cards on every system, with the Markdown view of the Conversation, so formatted text, details, pictures, selection and reactions work as they do there, and a card moves in the same frame as its code. On macOS a card keeps the native reply sheet and delete alert, also asks before a pending comment is removed, offers the permalink on the time of a comment, and opens its links in the browser. A full-width [separator bar](Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/native_diff/separators.rs) stands for unmodified lines. A press loads the head version of the file once and shows up to 100 lines; a gap of more than 100 lines has a button for each end that applies, and Expand all. The bar shows the loading state, and an error with Retry. Lines that do not agree with the patch never appear. With whitespace hidden, a hunk that leaves joins the gaps around it, and opened lines stay.
- **Diff bar.** A bar above the diff stays in Files changed, also with the file list hidden and while files load or fail: the commit button, the file count, "N test files hidden" as a button that shows them again, and "V / N viewed". The counts describe the whole pull request.
- **Diff settings.** The gear has Unified diff, Split diff, Wrap lines, Hide whitespace changes, Hide test files, Collapse all files or Expand all files, and Manage viewed on GitHub. The choices last for the window and are not saved. Wrap lines is off at first. With it, long lines break inside their column, after a space if one fits, the number stays on the first visual line, both sides of a pair take the height of the taller one, and there is no horizontal scroll. Whitespace is compared on this device: changed lines that differ only in whitespace are shown as unchanged, hunks without another change leave, and every line that stays keeps its GitHub address. A [path rule](Packages/Features/PullRequestFeature/PullRequestFeatureCore/src/test_files.rs) tells the test files. Hidden tests leave the list and the diff together. A file search, a link and a comment still reach them.
- **Commits.** The commit button lists the pull request's commits, newest first, with "All commits" above them. GitHub lists at most 250. The list loads when the menu is first used. One commit shows only its own diff, a merge commit against its first parent, and offers no line comments, Viewed or unmodified lines; a note says so. The full diff stays loaded. A commit that leaves the pull request gives way to All commits.
- **Review and lifecycle.** Pending review comments stay in local drafts until the review submits. The in-app review sheet focuses the editor and restores focus on dismissal. The confirming button of each review sheet uses the filled GitHub style. Return confirms a sheet without an editor, and Command-Return confirms the others. Archive and lock actions are plain rows below the participants. Merge status offers ready or draft and close or reopen. Show only the actions the viewer has rights to. A pending action replaces its icon with a spinner. Close and Archive ask for confirmation. Keep the GitHub routes for actions delegated to the browser. [Routing contract](PLAN-rust-frontend.md#github-destinations)
- **Comments on Linux and Windows.** The viewer draws its own sheet for a new comment and for a reply: a card over a scrim, with the title, the editor, "Markdown supported", Cancel and the filled submit button. "Add a comment…" stays in the row under the Conversation, so that a long timeline needs no scrolling to it; a reason takes its place when the person cannot comment. The sheet focuses the editor, keeps Tab inside, submits with Ctrl+Enter and keeps the draft on Escape, Cancel and every failure. Closing the window or quitting with a draft asks in a drawn alert whose safe answer is the default for Escape and Return. The alert shows every draft that would go, with "Copy text", names the count when there is more than one, and does not call a comment unsent while GitHub has not answered. "Add a comment…" is disabled while another change waits. When the sign-in ends or the account changes, a window with a draft stays open, says why, and sends nothing. A window without a draft closes. In Files changed, the card of a resolved thread starts folded to its header. The person's choice stays until the thread is resolved or reopened, and a jump to a comment opens its card.

[WindowChrome](Packages/SharedUI/DesignSystemUI/src/window_chrome.rs) owns shared toolbar and sidebar layout. Keep AppKit behind the [native viewer adapter](Packages/Features/PullRequestFeature/PullRequestFeature-macOS).

## App and Dock icons

AppKit lists the open windows in the Window menu and in the Dock menu: each PR viewer as "title · owner/repo #number", and Settings. The dashboard panel is not listed.

Generate the app, Dock and menu bar variants from [generate_icon_assets.swift](script/generate_icon_assets.swift). Build its executable into a task-owned scratch directory and run it from the repository root. Check the preview and both appearances.

- The app icon is an indigo squircle with a white branch graph, a green check dot and an orange dot. The Dock adapts to appearance and the menu bar uses the template glyph.
- Use opaque color stops for PDF highlights. Keep the Icon Composer source aligned when the mark changes.

## Accessibility

- Give every icon control a name and explicit role. Expose selected, expanded and disabled states. Use sensible Tab order, visible focus and Space/Return activation through the shared controls.
- Keep native decorative overlays out of the accessibility tree. Preserve control semantics in the GPUI element that handles interaction.
- Verify that keyboard focus moves through native and drawn content and returns to a sensible control after a menu, sheet or document closes.
- Keep status, errors and recovery actions understandable in both appearances and in solid mode.

## Verifying UI changes

1. Use the [macOS checks](skills/test/references/macos-checks.md) for locked Rust tests, Tuist build, the synthetic `render-fixture` app and the signed loopback. Capture native glass from the running window.
2. Compare the affected screen with the canvas and the corresponding reference. Match data, appearance and window size before and after where applicable. Cover loading, empty, stale or error states when the change affects them.
3. Give the lead the candidate SHA, fixture, appearance, window size and OS with links to redacted PNGs in AgentArtifacts. Run installed and UI fixtures serially where they share the desktop. Commit gallery replacements only when the work calls for them.
4. Record keyboard and accessibility results separately from screenshots. Identify the controls, focus traversal, activation and focus return that were exercised. Record live VoiceOver coverage or its scope exclusion.

## Implementation conventions

Reuse the shared token, component and host that already owns the interaction. Keep GitHub requests in the signed runtime. Record a design decision in the relevant plan before changing it. Preserve lightweight list rows and unanimated popup resizing.

## Product landing page
The static `docs/` presentation extends this product identity for the web. Its content is deliberately limited to the product description, introduction video, Homebrew installation, five native screenshots, GitHub and the creator's website. The native-app rules above continue to govern app UI.

- Audience: Mac developers checking PRs and Actions; the primary task is understanding the app and copying its installation commands.
- Direction: warm white document, dark indigo display type, lavender surfaces and the real app icon. The large video is the focal object; screenshots prove the product rather than decorate it. The video itself supplies the motion.
- Colors: page `#FBFAFF`, paper `#FFFFFF`, ink `#201A33`, muted `#62596F`, accent `#3B2F88`, hover `#2B2168`, soft `#F0EDF8`, line `#DFDAEA`, terminal `#201A33`, terminal ink `#F8F6FF`, terminal muted `#C4BBD9`, lavender `#BDA8FF`. Shadows use ink at 8% and 14% opacity.
- Typography: native system sans for display/body, system monospace for commands. Display fluid 44–80 px, section heading 32–48 px, body 18–20 px, small/body details 14–16 px. Display tracking -0.055em; body line-height 1.6.
- Layout: document owns scrolling; maximum content width 1120 px; page gutters 24 px mobile / 40 px desktop. Spacing on a 4 px grid: 4, 8, 12, 16, 24, 32, 40, 48, 64, 80, 96. Sections use 80–96 px desktop and 48–64 px mobile separation.
- Reusable primitives: pill links and copy button (default, hover, focus, pressed, success/failure text); eyebrow label; section heading; rounded media frame; screenshot figure with caption. Buttons have 44 px minimum targets, radius 12 px; media frames radius 24 px, inset screenshots radius 12 px. Neutral hairlines and soft shadows provide separation.
- Responsive behavior: two-column intro becomes one column below 1024 px; screenshot grid becomes one column below 640 px; commands wrap without truncating. Media retain explicit dimensions, video aspect ratio 16:9. Screenshots show full native views and can be opened directly for detail.
- Accessibility: semantic landmarks/headings, visible focus, descriptive image alternatives, native video controls with a text summary, no autoplay, no color-only status. Commands remain selectable when clipboard access is unavailable; copy results are announced in a polite live region. No decorative animation; hover color transitions are 160 ms and disabled for reduced motion.
- Notifications: one full-width gallery figure pairs the real Settings capture with success/failure job-alert copy and repository, event, workflow and job customization. Its image/caption columns stack below 640 px. The silent 25-second video uses the same capture in a dedicated notification scene.
- Accepted debt: none. Static HTML intentionally has no framework, analytics, external fonts or tracking.
