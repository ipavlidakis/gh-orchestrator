//! The app's own host evaluates the rules and GPUI shows the notices. The card of Settings
//! has no permission, menu or search field of the system, only a way to its settings.

pub use crate::backend::delivery::{activate, install};
pub use notifications_feature_core::{Configuration, Schedule};

pub fn permission(_: bool) {}
pub fn system_settings() {
    crate::platform::shell().open_notification_settings();
}
pub fn repository_menu(_: &str) {}
pub fn focus_search(_: &gpui::Window) {}
pub fn toolbar(_: &gpui::Window, _: Option<&str>) {}
