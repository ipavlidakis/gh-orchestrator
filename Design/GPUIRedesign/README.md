# GPUI app reference gallery

These images come from the Rust app’s `render-fixture` build on macOS 27.2.1 using synthetic repositories, pull requests, account and diagnostics. The source is main at `049315a` with the 0.9.11 version label. The native Dashboard, Settings, menu and Viewer images are running-window PNGs. The component samples use the GPUI control gallery.

| Surface | Light | Dark |
| --- | --- | --- |
| Dashboard | [Overview](dashboard.png) | [Overview](dashboard-dark.png) |
| Dashboard, expanded checks | [Expanded](dashboard-expanded.png) | [Expanded](dashboard-expanded-dark.png) |
| Dashboard, category menu | [Category menu](dashboard-category-menu.png) | [Category menu](dashboard-category-menu-dark.png) |
| Dashboard, More menu | [More menu](dashboard-menus.png) | [More menu](dashboard-menus-dark.png) |
| Settings, General | [General](settings-general.png) | [General](settings-general-dark.png) |
| Settings, GitHub | [GitHub](settings-github.png) | [GitHub](settings-github-dark.png) |
| Settings, Notifications | [Notifications](settings-notifications.png) | [Notifications](settings-notifications-dark.png) |
| Settings, Diagnostics | [Diagnostics](settings-diagnostics.png) | [Diagnostics](settings-diagnostics-dark.png) |
| Pull request, Conversation | [Conversation](viewer-conversation.png) | [Conversation](viewer-conversation-dark.png) |
| Pull request, Checks | [Checks](viewer-checks.png) | [Checks](viewer-checks-dark.png) |
| Pull request, Files changed | [Files changed](viewer-files.png) | [Files changed](viewer-files-dark.png) |
| Shared controls | [Controls](components.png) | [Controls](components-dark.png) |

Follow the [render-fixture commands](../../skills/test/references/macos-checks.md#render-fixture) to update the captures. Keep synthetic data and matched light/dark geometry. Check [UI patterns](../../UI_PATTERNS.md) for the corresponding components.

The [HTML mockups](mockups) and [package diagram](architecture.png) record the original design work. The maintained layer and dependency rules are in [ARCHITECTURE.md](../../ARCHITECTURE.md).
