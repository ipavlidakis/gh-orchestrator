use crate::{Composition, dispatch};
use gpui::App;
use platform_composition_core::{
    dashboard::Authority,
    frontend::{BackendStatus, Event},
};

// Host-zero account journey. The real typed UI actions still enter through account::act.
pub fn account_action(
    composition: &Composition,
    action: &account_feature_core::AccountAction,
    cx: &mut App,
) -> bool {
    use account_feature_core::AccountAction;
    if !composition.borrow().synthetic || std::env::var_os("GHO_FRONTEND_ACCOUNT_FIXTURE").is_none()
    {
        return false;
    }
    let status = match action {
        AccountAction::SignIn => BackendStatus::Authorizing {
            user_code: "7F3K-Q2LD".into(),
            verification_url: "https://github.com/login/device".into(),
        },
        AccountAction::CancelSignIn | AccountAction::SignOut => BackendStatus::SignedOut,
        AccountAction::CopyCode(_) | AccountAction::OpenVerificationPage(_) => {
            eprintln!("synthetic device action dispatched");
            return true;
        }
        AccountAction::Reconnect | AccountAction::UseGitHubCli | AccountAction::CheckGitHubCli => {
            return false;
        }
    };
    dispatch(composition, Event::BackendChanged(status), cx);
    true
}

/// Account controls for the loopback run. Each one uses the same action as its button.
pub(super) fn account_command(composition: &Composition, command: &str, cx: &mut App) -> bool {
    use account_feature_core::AccountAction;
    let action = match command {
        "account-pane" => {
            crate::settings::fixture_select(composition, settings_feature_core::Pane::Account, cx);
            return true;
        }
        "settings-key tab" | "settings-key enter" => {
            return self::command(composition, command, cx);
        }
        "account-use-cli" => AccountAction::UseGitHubCli,
        "account-check-cli" => AccountAction::CheckGitHubCli,
        "account-reconnect" => AccountAction::Reconnect,
        "account-disconnect" => AccountAction::SignOut,
        _ => return false,
    };
    crate::account::act(composition, action, cx);
    true
}

pub(super) fn command(composition: &Composition, command: &str, cx: &mut App) -> bool {
    if command == "update-settings" {
        crate::updater::open_settings(composition, cx);
        return true;
    }
    if command == "account-confirm"
        && std::env::var_os("GHO_FRONTEND_ACCOUNT_FIXTURE").is_some()
        && matches!(
            composition.borrow().frontend.backend_status(),
            BackendStatus::Authorizing { .. }
        )
    {
        dispatch(
            composition,
            Event::BackendChanged(BackendStatus::Ready(Authority([1; 16]))),
            cx,
        );
        return true;
    }
    if command == "settings-a11y" {
        let window = composition.borrow().settings;
        if let Some(window) = window {
            gpui::AnyWindowHandle::from(window)
                .update(cx, |_, window, _| {
                    if let Some(tree) = window.debug_a11y_tree_json() {
                        eprintln!("settings a11y {tree}");
                    }
                })
                .ok();
        }
        return true;
    }
    if let Some(offset) = command
        .strip_prefix("notifications-scroll ")
        .and_then(|offset| offset.parse::<f32>().ok())
    {
        crate::settings::fixture_scroll(composition, offset, cx);
        return true;
    }
    match command {
        "diagnostics-pane" => {
            crate::settings::fixture_select(
                composition,
                settings_feature_core::Pane::Diagnostics,
                cx,
            );
            return true;
        }
        "diagnostics-history" => {
            composition.borrow_mut().diagnostics = serde_json::from_value(serde_json::json!([
                {"id": "test-1", "method": "POST", "endpoint": "api.github.com/graphql",
                 "operation": "DashboardPullRequests", "status": 200,
                 "rateLimit": {"remaining": 4860, "resource": "graphql"}},
                {"id": "test-2", "method": "GET", "endpoint": "api.github.com/fixture",
                 "errorMessage": "GitHub transport failed."}
            ]))
            .expect("fixture diagnostics");
            cx.refresh_windows();
            return true;
        }
        "notification-catalog-failure" => {
            crate::settings::fixture_catalog_failure(composition, cx);
            return true;
        }
        _ => {}
    }
    let key = match command {
        "settings-key tab" => Some("tab"),
        "settings-key shift-tab" => Some("shift-tab"),
        "settings-key up" => Some("up"),
        "settings-key down" => Some("down"),
        "settings-key left" => Some("left"),
        "settings-key right" => Some("right"),
        "settings-key space" => Some("space"),
        "settings-key enter" => Some("enter"),
        "settings-key backspace" => Some("backspace"),
        _ => None,
    };
    if let Some(key) = key {
        let window = composition.borrow().settings;
        if let Some(window) = window {
            let key = gpui::Keystroke::parse(key).expect("fixture key");
            gpui::AnyWindowHandle::from(window)
                .update(cx, |_, window, cx| window.dispatch_keystroke(key, cx))
                .ok();
        }
        return true;
    }
    false
}
