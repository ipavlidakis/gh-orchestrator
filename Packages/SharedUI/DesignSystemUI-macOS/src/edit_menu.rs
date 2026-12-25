use gpui::{App, KeyBinding, Menu, MenuItem, OsAction};

gpui::actions!(gh_native_edit, [Cut, Copy, Paste, SelectAll]);

/// Expose standard edit commands to the current AppKit first responder.
pub fn install_edit_menu(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
    ]);
    cx.set_menus([
        Menu::new("GHOrchestrator"),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::separator(),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
    ]);
}
