use crate::Composition;
use gpui::App;

/// Account controls for the loopback run. Reconnect uses the same action as its button.
pub(super) fn account_command(composition: &Composition, command: &str, cx: &mut App) -> bool {
    match command {
        "account-pane" => {
            crate::settings::fixture_select(composition, settings_feature_core::Pane::Account, cx);
            true
        }
        "settings-key tab" | "settings-key enter" => self::command(composition, command, cx),
        "account-reconnect" => {
            crate::backend::reconnect(composition, cx);
            true
        }
        _ => false,
    }
}

pub(super) fn command(composition: &Composition, command: &str, cx: &mut App) -> bool {
    if command == "update-settings" {
        crate::updater::open_settings(composition, cx);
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
