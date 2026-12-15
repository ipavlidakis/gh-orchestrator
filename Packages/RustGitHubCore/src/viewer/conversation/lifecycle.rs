use super::summary::{
    ViewerMergeMethod, ViewerMergeRepository, auto_merge_method, merge_repository,
};
use crate::dashboard::DashboardAddress;
use crate::json::{self, Value, swift_integer};
use crate::reads::{Completion, ReadKind, ReadRequest, Subscription};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{GRAPHQL_RESPONSE_BYTES, field, optional, string};

pub(super) const OPERATION: &str = "pullRequestLifecycleStatus";
pub(super) const FIELDS: &str = "id state isDraft isArchived viewerDidAuthor viewerCanClose viewerCanReopen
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

/// Fresh admission and the prior matching subscribers to notify of cancellation.
/// Route invalidations even when a throttle rejects the new subscription.
pub struct ViewerLifecycleRefresh {
    pub subscription: Result<Subscription, ViewerReadError>,
    pub invalidated: Vec<Completion>,
}

pub(super) fn matches(request: &ReadRequest, address: &DashboardAddress) -> bool {
    if request.kind != ReadKind::GraphQl || request.operation != OPERATION {
        return false;
    }
    let Some(body) = request.body.as_deref() else {
        return false;
    };
    let Ok(body) = json::parse(body, GRAPHQL_RESPONSE_BYTES) else {
        return false;
    };
    let Some(variables) = body.get("variables") else {
        return false;
    };
    variables
        .get("owner")
        .and_then(Value::as_str)
        .is_some_and(|owner| owner.eq_ignore_ascii_case(&address.owner))
        && variables
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.eq_ignore_ascii_case(&address.repository))
        && variables.get("number").and_then(swift_integer) == Some(address.number)
}

pub(super) fn decode(pr: &Value) -> Result<ViewerLifecycleStatus, ViewerReadError> {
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
        viewer_did_author: optional(pr, "viewerDidAuthor", Value::as_bool)?,
        viewer_can_close: optional(pr, "viewerCanClose", Value::as_bool)?,
        viewer_can_reopen: optional(pr, "viewerCanReopen", Value::as_bool)?,
        repository: merge_repository(pr)?,
        auto_merge_method: auto_merge_method(pr)?,
    })
}
