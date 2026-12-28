#![forbid(unsafe_code)]

pub mod actions;
pub mod activity_filter;
pub mod checks;
pub mod document;
#[cfg(any(test, feature = "render-fixture"))]
pub mod fixture;
#[cfg(feature = "native-diff-trial")]
pub mod native_diff;
pub mod picker;
pub mod review;
pub mod reviewers;
pub mod sheet;
pub mod sidebar;
pub mod state;

use gh_backend::viewer as wire;
