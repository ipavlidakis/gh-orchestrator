#![forbid(unsafe_code)]

/// The key that reloads a pull request, as a message names it.
pub const REFRESH_KEY: &str = if cfg!(target_os = "macos") {
    "Command-R"
} else {
    "Ctrl+R"
};

pub mod actions;
pub mod activity_filter;
pub mod checks;
pub mod document;
#[cfg(any(test, feature = "render-fixture"))]
pub mod fixture;
pub mod html;
pub mod native_diff;
pub mod picker;
pub mod review;
pub mod reviewers;
pub mod sheet;
pub mod sidebar;
pub mod state;

use gh_backend::viewer as wire;
