#![forbid(unsafe_code)]

pub mod actions;
pub mod checks;
pub mod document;
#[cfg(any(test, feature = "render-fixture"))]
pub mod fixture;
pub mod inspector;
pub mod review;
pub mod sheet;
pub mod sidebar;
pub mod state;

use gh_backend::viewer as wire;
