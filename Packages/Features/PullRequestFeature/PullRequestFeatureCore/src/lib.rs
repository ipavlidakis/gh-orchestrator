#![forbid(unsafe_code)]

pub use gh_backend::REFRESH_KEY;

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
pub mod test_files;

use gh_backend::viewer as wire;
