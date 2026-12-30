//! The updater is macOS-only for now. Settings says so.

use crate::{dispatch, platform};
use gh_design_system::{Palette, form_group, form_row};
use gpui::{App, Global};
use platform_composition_core::{frontend::Event, updater::Updater};

pub struct Updates {
    pub state: Updater,
    pub build: String,
}

impl Global for Updates {}

#[cfg(test)]
pub fn start_idle(cx: &mut App) {
    start(false, true, cx);
}

pub fn start(automatic: bool, _synthetic: bool, cx: &mut App) {
    cx.set_global(Updates {
        state: Updater::new(platform::shell().version().to_owned(), automatic),
        build: String::new(),
    });
}

pub fn stop(_: &mut App) {}

pub fn set_automatic(_: bool, _: &mut App) {}

pub fn has_update(_: &App) -> bool {
    false
}

pub fn open_settings(composition: &crate::Composition, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| settings.show_general(cx))
            .ok();
    }
    dispatch(composition, Event::OpenSettings, cx);
}

pub fn settings_panel(_: &Updates, _: bool, p: Palette, _: &crate::Composition) -> gpui::Div {
    form_group(
        "Updates",
        [form_row(
            "Updates are not available on this system yet",
            Some("New versions are on GitHub.".into()),
            gpui::div(),
            p,
        )],
        None,
        p,
    )
}
