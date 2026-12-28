# UI patterns

Use this map to find the control, its action owner and a shipping screen before changing an interaction. The [design guide](DESIGN.md) defines appearance and the [reference gallery](Design/GPUIRedesign/README.md) records synthetic captures in both appearances.

## Shared controls

| Interaction | Component and behavior | Reference |
| --- | --- | --- |
| Activate a command | [`button` and `toolbar_icon_button`][buttons] provide a named action, visible focus, click, Space and Return. Native glass is decorative and forwards no separate action. | [Components][gallery] |
| Open a menu | [`pop_up_button` and `toolbar_pop_up_button`][buttons] expose the selection and expanded state. [`NativeMenu`][menu] anchors the AppKit menu on its control and returns a single selection. | [Dashboard menus][dashboard-menu] |
| Change a preference | [`checkbox`, `toggle_switch`, `segmented_control`][selection] and [`stepper_arrows`][stepper] present current value and availability. Group related controls with [`form_group` and `form_row`][form]. | [Settings General][general] |
| Type and search | [`TextFieldPort`][ports] hosts a native field for editing, focus and commands. The feature owns the query and results. | [Notifications][notifications], [Files changed][files] |
| Traverse or select rows | [`ListSelection`][list] owns the selected row and reveals it when navigation changes. [`root` and `focus_first`][focus] establish Tab traversal and the initial stop. | [Components][gallery], [Notifications][notifications] |
| Show state or disclose details | [`status_chip`][indicators] pairs appearance with text. [`disclosure`][buttons] reports expanded state. [`check_row` and `details`][checks-ui] share check status, duration and useful failure details. | [Dashboard][dashboard], [Viewer Checks][checks] |

## Product surfaces

| Interaction | Owner and behavior | Reference |
| --- | --- | --- |
| Open or dismiss the menu-bar panel | [`Dashboard` and `DashboardHost`][dashboard-host] route the status item, focus and dismissal. The panel conforms to its content and the active display. | [Dashboard][dashboard] |
| Change dashboard category, filter, sort or open Settings | [Dashboard menu builder][dashboard-menus] models the category, repository, Sort and More choices. Filter and Sort apply locally. Category changes select a different feed. | [Dashboard menus][dashboard-menu] |
| Expand a repository, open a pull request, its checks or its discussion | [Dashboard list][dashboard-view] owns repository disclosure. [`pull_request`][dashboard-pr] opens the pull request, and its check tally opens Checks. The comment count opens the discussion. | [Dashboard expanded][dashboard-expanded] |
| Read partial or stale status and retry | [Dashboard toolbar][dashboard-toolbar] exposes the partial-access explanation on hover and keyboard activation. The [listing][dashboard-view] preserves accessible rows and exposes Retry for a failed refresh. [`auth_panel`][account-ui] provides the account recovery action when needed. | [Dashboard][dashboard], [GitHub Settings][github] |
| Choose a Settings pane | [Settings `layout` and `page`][settings-ui] arrange chrome, sidebar and pane. The [AppKit source list][settings-sidebar] owns native sidebar interaction. | [Settings General][general] |
| Reconnect to GitHub CLI | [`auth_panel`][account-ui] displays the login or the reason sign-in failed and its remediation. The host handles reconnect and account changes. | [GitHub Settings][github] |
| Manage repository alerts | [`NotificationPane` and `NotificationFocus`][notifications-ui] pair repository search and selection with workflow, job and event options. | [Notifications][notifications] |
| Inspect request history and limits | [Settings `diagnostics`][settings-ui] presents the history and result limits. The [Settings host][settings-host] handles export. | [Diagnostics][diagnostics] |
| Navigate PR sections, inspector and GitHub | [Viewer `toolbar`][viewer-toolbar] owns section selection, the sidebar toggle, the repository link to GitHub, the Files changed actions and the refresh indicator. A segment `note` marks an unsent review, and `more` adds a plus sign to a partial count. Command-R and Refresh in the View menu both call `Viewer::refresh`; the native host catches the key while a page, a field or a sheet has the focus. [`conversation_sidebar`][conversation-ui] shows reviewers, metadata, participants and the permitted archive and lock actions. | [Conversation][conversation], [Checks][checks] |
| Filter the timeline | [Viewer `activity_section`][viewer-activity] selects one kind of activity and offers View all activity. Core sends the hidden row IDs, and the page keeps the reading position. | [Conversation][conversation] |
| Change pull request metadata | [Viewer `edit_control` and `picker_popover`][viewer-picker] supply the gear, the spinner and the shared searchable picker. The picker takes one or several choices, people, teams, labels, projects and a project Status. Add a [`Field`][metadata-field] for a new section. The page header owns the inline title editor. | [Conversation][conversation] |
| List, filter and open review threads | [`comments_panel`][viewer-comments] owns the segments, filter and sort menus and thread rows. A row opens its thread in Files changed, or in Conversation when its file left the diff. | |
| See why a pull request can or cannot merge, and merge it | [`merge_button` and `merge_panel`][viewer-merge] show the state and the permitted actions. [`permits_merge`][merge-state] is the only admission rule. [`ViewerReviewSheet`][review-sheet] confirms each change. | |
| Show the pull request state at the top of Conversation | Core [`status`][status-card] chooses every word, count and action. [`status_header`][status-header] adds the colours and routes the controls. The conversation page draws the card and replaces only the card when it changes. | |
| Inspect check logs or Actions details | [Viewer `checks_panel`][viewer-checks] and shared [check rows][checks-ui] expose details and preserve the exact external route supplied for the run, job or check. | [Checks][checks] |
| Read, select or copy code, or comment on lines | [`NativeDiff`][native-diff] owns the layout, the text selection, the line selection and the comment button. [`ViewerNativeCards`][native-cards] hosts the comment cards. | [Files changed][files] |
| Filter files, move the divider or change Viewed | [Viewer file tree][viewer-files] owns selection and divider width. [`ViewerFileFooter`][files-footer] hosts search and file filters. [`headers.rs`][files-header] provides disclosure and Viewed. | [Files changed][files] |
| Comment on a line, reply or submit a review | [`ViewerWebHost`][web-host] carries document intent to the viewer. [`ViewerReviewSheet`][review-sheet] and [`ViewerFinishReviewSheet`][finish-review] own the native editor and confirmation. Preserve drafts and focus on failure or cancellation. | [Files changed][files], [Conversation][conversation] |

[viewer-comments]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/comments.rs
[viewer-merge]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/merge.rs
[status-card]: Packages/Features/PullRequestFeature/PullRequestFeatureCore/src/document/status.rs
[status-header]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/status_header.rs
[merge-state]: Packages/Features/PullRequestFeature/PullRequestFeatureCore/src/state/merge.rs
[buttons]: Packages/SharedUI/DesignSystemUI/src/standard/buttons.rs
[selection]: Packages/SharedUI/DesignSystemUI/src/standard/selection.rs
[stepper]: Packages/SharedUI/DesignSystemUI/src/standard/stepper.rs
[indicators]: Packages/SharedUI/DesignSystemUI/src/standard/indicators.rs
[form]: Packages/SharedUI/DesignSystemUI/src/grouped_form.rs
[list]: Packages/SharedUI/DesignSystemUI/src/selection_list.rs
[focus]: Packages/SharedUI/DesignSystemUI/src/focus.rs
[menu]: Packages/SharedUI/DesignSystemUI-macOS/NativeMenu.swift
[ports]: Packages/SharedUI/DesignSystemUI/src/native_controls.rs
[settings-sidebar]: Packages/SharedUI/DesignSystemUI-macOS/src/settings_sidebar.rs
[dashboard-host]: Packages/PlatformComposition/PlatformCompositionUI/src/dashboard.rs
[dashboard-view]: Packages/Features/DashboardFeature/DashboardFeatureUI/src/lib.rs
[dashboard-toolbar]: Packages/Features/DashboardFeature/DashboardFeatureUI/src/toolbar.rs
[dashboard-pr]: Packages/Features/DashboardFeature/DashboardFeatureUI/src/pull_request.rs
[dashboard-menus]: Packages/Features/DashboardFeature/DashboardFeatureUI/src/menus.rs
[account-ui]: Packages/Features/AccountFeature/AccountFeatureUI/src/lib.rs
[checks-ui]: Packages/Features/ChecksFeature/ChecksFeatureUI/src/lib.rs
[settings-host]: Packages/PlatformComposition/PlatformCompositionUI/src/settings.rs
[settings-ui]: Packages/Features/SettingsFeature/SettingsFeatureUI/src/lib.rs
[notifications-ui]: Packages/Features/NotificationsFeature/NotificationsFeatureUI/src/lib.rs
[viewer-toolbar]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/chrome.rs
[conversation-ui]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/conversation.rs
[viewer-activity]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/activity.rs
[viewer-picker]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/picker.rs
[metadata-field]: Packages/Features/PullRequestFeature/PullRequestFeatureCore/src/review/metadata.rs
[viewer-checks]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/checks.rs
[viewer-files]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/files.rs
[files-header]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/native_diff/headers.rs
[native-diff]: Packages/Features/PullRequestFeature/PullRequestFeatureUI/src/view/native_diff.rs
[native-cards]: Packages/Features/PullRequestFeature/PullRequestFeature-macOS/Swift/ViewerNativeCards.swift
[files-footer]: Packages/Features/PullRequestFeature/PullRequestFeature-macOS/Swift/ViewerFileFooter.swift
[web-host]: Packages/Features/PullRequestFeature/PullRequestFeature-macOS/Swift/ViewerWebHost.swift
[review-sheet]: Packages/Features/PullRequestFeature/PullRequestFeature-macOS/Swift/ViewerReviewSheet.swift
[finish-review]: Packages/Features/PullRequestFeature/PullRequestFeature-macOS/Swift/ViewerFinishReviewSheet.swift
[gallery]: Design/GPUIRedesign/components.png
[dashboard]: Design/GPUIRedesign/dashboard.png
[dashboard-expanded]: Design/GPUIRedesign/dashboard-expanded.png
[dashboard-menu]: Design/GPUIRedesign/dashboard-menus.png
[general]: Design/GPUIRedesign/settings-general.png
[github]: Design/GPUIRedesign/settings-github.png
[notifications]: Design/GPUIRedesign/settings-notifications.png
[diagnostics]: Design/GPUIRedesign/settings-diagnostics.png
[conversation]: Design/GPUIRedesign/viewer-conversation.png
[checks]: Design/GPUIRedesign/viewer-checks.png
[files]: Design/GPUIRedesign/viewer-files.png
