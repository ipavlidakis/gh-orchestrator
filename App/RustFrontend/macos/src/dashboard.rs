use crate::{Shell, account, backend, clock, dispatch, failure, platform, updater};
use account_feature_core::AccountAction;
use dashboard_feature_ui::{Action, Data, Host};
use gh_design_system::Palette;
use gh_rust_frontend::{
    dashboard::BackendFailure,
    frontend::{BackendStatus, Event},
};
use gpui::{App, Window};
use std::cmp::Ordering;

pub type Dashboard = dashboard_feature_ui::Dashboard<DashboardHost>;

pub struct DashboardHost;

impl Host for DashboardHost {
    fn data(cx: &App) -> Data<'_> {
        let shell = cx.global::<Shell>();
        let frontend = &shell.frontend;
        Data {
            dashboard: frontend.dashboard(),
            settings: frontend.settings(),
            backend: frontend.backend_status(),
            account: shell.account.as_deref(),
            expanded_checks: frontend.expanded_checks(),
            updated_at_ms: shell.dashboard_updated_at_ms,
            graphql_remaining: shell
                .diagnostics
                .iter()
                .rev()
                .filter_map(|record| record.rate_limit.as_ref())
                .find(|quota| quota.resource == "graphql")
                .map(|quota| quota.remaining),
        }
    }

    fn act(action: Action, cx: &mut App) {
        let event = match action {
            Action::ChangeSettings(change) => Event::ChangeSettings(change),
            Action::Refresh => {
                if matches!(
                    cx.global::<Shell>().frontend.backend_status(),
                    BackendStatus::Failed(_)
                ) {
                    return backend::start(cx);
                }
                Event::Refresh
            }
            Action::OpenSettings => Event::OpenSettings,
            Action::Quit => return cx.quit(),
            Action::OpenUpdate => return updater::open_settings(cx),
            Action::OpenPullRequest(address) => Event::OpenPullRequest(address),
            Action::ToggleChecks(address) => Event::ToggleChecks(address),
            Action::OpenReviewComments(address) => Event::OpenReviewComments {
                address,
                thread_url: None,
            },
            Action::OpenGitHub(url) => Event::OpenGitHub(url),
        };
        dispatch(event, cx);
    }

    fn account(action: AccountAction, cx: &mut App) {
        account::act(action, cx);
    }

    fn palette() -> Palette {
        platform::palette()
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

    fn resize(height: f32, window: &mut Window, cx: &mut App) {
        crate::resize_dashboard(height, window, cx);
    }

    fn menu_port() -> &'static dyn gh_design_system::MenuPort {
        &gh_design_system_macos::NativeControls
    }

    fn dismiss(cx: &mut App) {
        crate::dismiss_dashboard(true, cx);
    }
}
