use super::summary::{
    ViewerMergeMethod, ViewerMergeRepository, auto_merge_method, merge_repository,
};
use crate::dashboard::DashboardAddress;
use crate::json::Value;
use crate::reads::ReadRequest;
use crate::viewer::ViewerReadError;
use crate::viewer::http::{
    field, matches_graphql_variables, matches_pull_request, optional, string,
};

pub(super) const OPERATION: &str = "pullRequestLifecycleStatus";
pub(crate) const FIELDS: &str = "id state isDraft isArchived locked viewerDidAuthor viewerCanClose viewerCanReopen
repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }
autoMergeRequest { mergeMethod }";

/// The freshly read lifecycle state and viewer capabilities. These describe
/// GitHub's response to a read.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerLifecycleStatus {
    pub id: String,
    pub state: ViewerLifecycleState,
    pub is_draft: bool,
    pub is_archived: Option<bool>,
    pub locked: Option<bool>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_close: Option<bool>,
    pub viewer_can_reopen: Option<bool>,
    pub repository: Option<ViewerMergeRepository>,
    pub auto_merge_method: Option<ViewerMergeMethod>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerLifecycleState {
    Open,
    Closed,
    Merged,
}

pub(super) fn matches(request: &ReadRequest, address: &DashboardAddress) -> bool {
    matches_graphql_variables(request, OPERATION, |variables| {
        matches_pull_request(variables, address)
    })
}

pub(crate) fn decode(pr: &Value) -> Result<ViewerLifecycleStatus, ViewerReadError> {
    Ok(ViewerLifecycleStatus {
        id: field(pr, "id", string)?,
        state: field(pr, "state", |value| match value.as_str()? {
            "OPEN" => Some(ViewerLifecycleState::Open),
            "CLOSED" => Some(ViewerLifecycleState::Closed),
            "MERGED" => Some(ViewerLifecycleState::Merged),
            _ => None,
        })?,
        is_draft: field(pr, "isDraft", Value::as_bool)?,
        is_archived: optional(pr, "isArchived", Value::as_bool)?,
        locked: optional(pr, "locked", Value::as_bool)?,
        viewer_did_author: optional(pr, "viewerDidAuthor", Value::as_bool)?,
        viewer_can_close: optional(pr, "viewerCanClose", Value::as_bool)?,
        viewer_can_reopen: optional(pr, "viewerCanReopen", Value::as_bool)?,
        repository: merge_repository(pr)?,
        auto_merge_method: auto_merge_method(pr)?,
    })
}
