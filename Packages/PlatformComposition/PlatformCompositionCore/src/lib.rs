#![forbid(unsafe_code)]

//! Toolkit-independent state, settings and shell effects for GHOrchestrator.

pub use gh_models::{checks, dashboard, time};
pub use gh_presentation as viewer;
pub use gh_settings as settings;

mod effects;
pub mod frontend;
pub use updater_feature_core as updater;
