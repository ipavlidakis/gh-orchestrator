//! Notifications are macOS-only for now.

pub use notifications_feature_core::{Configuration, Schedule};
use uuid::Uuid;

pub fn install(_: &crate::Composition) {}
pub fn activate(_: Option<Uuid>) {}
pub fn permission(_: bool) {}
pub fn system_settings() {}
pub fn repository_menu(_: &str) {}
pub fn focus_search(_: &gpui::Window) {}
pub fn toolbar(_: &gpui::Window, _: Option<&str>) {}
