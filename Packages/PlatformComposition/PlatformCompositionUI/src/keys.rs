//! The keys of the app on every system.

use dashboard_feature_ui::Dismiss;
use gh_design_system::{BackTab, Press, Tab, bind_menu_keys, bind_text_field_keys};
use gpui::{App, KeyBinding};
use pull_request_feature_ui::{
    PICKER, PICKER_RESULTS, PickerApply, PickerCancel, PickerDown, PickerToggle, PickerUp, RENAME,
    RefreshPullRequest, RenameSubmit, SHEET, SheetCancel, SheetSubmit,
};

/// Command on macOS, Control elsewhere.
const APPLY: &str = if cfg!(target_os = "macos") {
    "cmd-enter"
} else {
    "ctrl-enter"
};
const REFRESH: &str = if cfg!(target_os = "macos") {
    "cmd-r"
} else {
    "ctrl-r"
};

/// Binds the keys once. `drawn_fields` is for systems whose text fields GPUI
/// draws. macOS has native fields, and these keys would replace the key
/// equivalents of its Edit menu.
pub(super) fn bind(drawn_fields: bool, cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Tab, None),
        KeyBinding::new("shift-tab", BackTab, None),
        KeyBinding::new("enter", Press, None),
        KeyBinding::new("space", Press, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("escape", SheetCancel, Some(SHEET)),
        KeyBinding::new("enter", RenameSubmit, Some(RENAME)),
        KeyBinding::new(APPLY, SheetSubmit, Some(SHEET)),
        KeyBinding::new("escape", PickerCancel, Some(PICKER)),
        KeyBinding::new(APPLY, PickerApply, Some(PICKER)),
        KeyBinding::new("up", PickerUp, Some(PICKER_RESULTS)),
        KeyBinding::new("down", PickerDown, Some(PICKER_RESULTS)),
        KeyBinding::new("enter", PickerToggle, Some(PICKER_RESULTS)),
        KeyBinding::new(REFRESH, RefreshPullRequest, None),
    ]);
    if drawn_fields {
        bind_text_field_keys(cx);
    }
    // Last, so that an open menu wins over the keys above.
    bind_menu_keys(cx);
}

#[cfg(test)]
mod tests;
