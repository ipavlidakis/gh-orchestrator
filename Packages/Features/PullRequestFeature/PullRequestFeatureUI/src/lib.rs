#![forbid(unsafe_code)]

pub mod actions;
pub mod commands;
pub mod host;
mod view;

#[cfg(feature = "native-diff-trial")]
pub use view::native_diff::NativeDiff;
pub use view::{
    PICKER, PICKER_RESULTS, PickerApply, PickerCancel, PickerDown, PickerToggle, PickerUp,
    RefreshPullRequest, Viewer, status_card_event,
};

use gh_backend::viewer as wire;
use pull_request_feature_core::{
    activity_filter as activity, document, picker, review, reviewers, sheet, sidebar, state,
};
