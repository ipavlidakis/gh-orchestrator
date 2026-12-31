use gh_design_system::{Copy, Cut, Paste, SelectAll};
use gpui::{App, KeyBinding, Menu, MenuItem, OsAction};

/// Expose standard edit commands to the current AppKit first responder, then the menus of the app.
pub fn install_menus(menus: impl IntoIterator<Item = Menu>, cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
    ]);
    let standard = [
        Menu::new("GHOrchestrator"),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::separator(),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
    ];
    // GPUI makes the menu named "Window" the AppKit windows menu. AppKit then lists
    // the open windows there and in the Dock menu.
    let windows = Menu::new("Window");
    cx.set_menus(standard.into_iter().chain(menus).chain([windows]));
}
