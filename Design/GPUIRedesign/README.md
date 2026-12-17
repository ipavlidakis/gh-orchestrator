# GPUI redesign mockups

These images show the target look of each surface for [milestone 4](https://github.com/ipavlidakis/gh-orchestrator/milestone/4). The [plan](../../PLAN-gpui-redesign.md) explains the work.

The images are HTML drawings. They are not captures of the app. Each surface issue replaces its drawing with a capture of the real GPUI view.

| Image | Surface |
| --- | --- |
| [dashboard.png](dashboard.png), [dashboard-dark.png](dashboard-dark.png) | Dashboard, default and expanded checks |
| [dashboard-menus.png](dashboard-menus.png) | Dashboard menus |
| [settings-general.png](settings-general.png), [settings-general-dark.png](settings-general-dark.png) | Settings, General |
| [settings-github.png](settings-github.png) | Settings, GitHub, with the sign-in states |
| [settings-notifications.png](settings-notifications.png) | Settings, Notifications |
| [settings-diagnostics.png](settings-diagnostics.png) | Settings, Diagnostics |
| [viewer-checks.png](viewer-checks.png), [viewer-checks-dark.png](viewer-checks-dark.png) | Pull request window, Checks |
| [viewer-files.png](viewer-files.png) | Pull request window, Files changed |
| [components.png](components.png), [components-dark.png](components-dark.png) | Design system components |
| [architecture.png](architecture.png) | Package layers |

## Change a mockup

1. Edit the page in [mockups](mockups). Shared tokens are in [mock.css](mockups/mock.css).
2. Run `./mockups/render.sh` to render all pages. Give page names to render only those pages.
3. Commit the page and its image together.

The script uses Google Chrome in headless mode. A page name that ends in `#dark` renders the dark appearance.

All data in the mockups is synthetic.
