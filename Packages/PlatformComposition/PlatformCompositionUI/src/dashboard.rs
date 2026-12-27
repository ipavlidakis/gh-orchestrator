use crate::{Composition, backend, clock, dispatch, failure, platform, updater};
use dashboard_feature_ui::{Action, Data, Host};
use gh_design_system::Palette;
use gpui::{App, Window};
use platform_composition_core::{
    dashboard::BackendFailure,
    frontend::{BackendStatus, Event},
};
use std::cmp::Ordering;

pub type Dashboard = dashboard_feature_ui::Dashboard<DashboardHost>;

#[derive(Clone)]
pub struct DashboardHost(pub(crate) Composition);

impl Host for DashboardHost {
    fn with_data<T>(&self, render: impl FnOnce(Data<'_>) -> T) -> T {
        let shell = self.0.borrow();
        let frontend = &shell.frontend;
        render(Data {
            dashboard: frontend.dashboard(),
            settings: frontend.settings(),
            backend: frontend.backend_status(),
            cli_failure: shell.cli_failure,
            expanded_checks: frontend.expanded_checks(),
            graphql_remaining: shell
                .diagnostics
                .iter()
                .rev()
                .filter_map(|record| record.rate_limit.as_ref())
                .find(|quota| quota.resource == "graphql")
                .map(|quota| quota.remaining),
        })
    }

    fn act(&self, action: Action, cx: &mut App) {
        let event = match action {
            Action::ChangeSettings(change) => Event::ChangeSettings(change),
            Action::Refresh => {
                if matches!(
                    self.0.borrow().frontend.backend_status(),
                    BackendStatus::Failed(_)
                ) {
                    return backend::start(&self.0, cx);
                }
                Event::Refresh
            }
            Action::Quit => return cx.quit(),
            Action::OpenSettings => Event::OpenSettings,
            Action::OpenUpdate => return updater::open_settings(&self.0, cx),
            Action::OpenPullRequest(address) => Event::OpenPullRequest(address),
            Action::ToggleChecks(address) => Event::ToggleChecks(address),
            Action::OpenReviewComments(address) => Event::OpenReviewComments {
                address,
                thread_url: None,
            },
            Action::OpenGitHub(url) => Event::OpenGitHub(url),
        };
        dispatch(&self.0, event, cx);
    }

    fn reconnect(&self, cx: &mut App) {
        backend::reconnect(&self.0, cx);
    }

    fn has_glass() -> bool {
        gh_platform_macos::dashboard_has_glass()
    }

    fn glass_layout(bounds: Option<gpui::Bounds<gpui::Pixels>>, filtered: bool, warning: bool) {
        gh_platform_macos::dashboard_glass(bounds.map(native_frame), filtered, warning);
    }

    fn glass_outline(index: u8, color: gpui::Rgba) {
        gh_platform_macos::dashboard_glass_outline(index, color.into());
    }

    fn category_glass(bounds: Option<gpui::Bounds<gpui::Pixels>>, selection: &str) {
        gh_platform_macos::dashboard_category_glass(bounds.map(native_frame), selection);
    }

    fn category_glass_outline(color: gpui::Rgba) {
        gh_platform_macos::dashboard_category_glass_outline(color.into());
    }

    fn palette(window: &Window) -> Palette {
        platform::palette(window)
    }

    fn compare_names(left: &str, right: &str) -> Ordering {
        platform::compare_names(left, right)
    }

    fn failure(error: &BackendFailure) -> String {
        failure::failure(error)
    }

    fn now_ms() -> i64 {
        clock::now_ms()
    }

    fn has_update(cx: &App) -> bool {
        updater::has_update(cx)
    }

    fn resize(&self, height: f32, window: &mut Window, cx: &mut App) {
        crate::resize_dashboard(&self.0, height, window, cx);
    }

    fn menu_port() -> &'static dyn gh_design_system::MenuPort {
        &gh_design_system_macos::NativeControls
    }

    fn dismiss(&self, cx: &mut App) {
        crate::dismiss_dashboard(&self.0, true, cx);
    }
}

fn native_frame(bounds: gpui::Bounds<gpui::Pixels>) -> [f64; 4] {
    [
        f64::from(f32::from(bounds.origin.x)),
        f64::from(f32::from(bounds.origin.y)),
        f64::from(f32::from(bounds.size.width)),
        f64::from(f32::from(bounds.size.height)),
    ]
}
