#![forbid(unsafe_code)]

pub mod actions;
pub mod commands;
pub mod host;
mod view;

#[cfg(feature = "render-fixture")]
pub use view::conversation_native::samples as conversation_samples;
pub use view::conversation_native::{ConversationView, OpenLink, Source};
pub use view::native_diff::{NativeDiff, is_styling};
pub use view::{
    PICKER, PICKER_RESULTS, PickerApply, PickerCancel, PickerDown, PickerToggle, PickerUp,
    RefreshPullRequest, Viewer, status_card_event,
};

use gh_backend::viewer as wire;
use pull_request_feature_core::{
    activity_filter as activity, document, picker, review, reviewers, sheet, sidebar, state,
};
