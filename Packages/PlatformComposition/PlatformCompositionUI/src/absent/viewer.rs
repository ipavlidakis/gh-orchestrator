//! The pull request window is macOS-only for now. A pull request opens in the browser.

use crate::{Composition, platform};
use gpui::App;

pub(super) fn install(_: &Composition, _: &mut App) {}

pub(super) fn refresh_appearance(_: &mut App) {}

pub(super) fn window_count(_: &mut App) -> usize {
    0
}

pub(super) fn route(_: &Composition, url: &str, _: &mut App) {
    platform::open_url(url);
}

pub(super) fn session_changed(_: &Composition, _: &mut App) {}
