use super::metadata::{self, ViewerMetadata};
use super::{ViewerActor, ViewerConnection, actor, connection};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, swift_integer};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional, string};
use std::time::SystemTime;

macro_rules! review_request_fields {
    () => {
        "reviewRequests(first: 100) {
  pageInfo { hasNextPage endCursor }
  nodes { id requestedReviewer {
    __typename
    ... on User { id login name avatarUrl(size: 56) url }
    ... on Bot { id login avatarUrl(size: 56) url }
  } }
}"
    };
}
pub(crate) use review_request_fields;

pub(crate) const FIELDS: &str = concat!(
    "id locked isArchived viewerCanUpdate viewerDidAuthor viewerCanClose viewerCanReopen title body bodyHTML state isDraft createdAt author { login avatarUrl(size: 56) url }
headRefName baseRefName additions deletions changedFiles mergeable reviewDecision
baseRefOid headRefOid mergeStateStatus isMergeQueueEnabled viewerCanMergeAsAdmin viewerCanEnableAutoMerge viewerCanDisableAutoMerge
repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }
autoMergeRequest { mergeMethod }\n",
    review_request_fields!(),
    "\nparticipants(first: 100) { totalCount nodes { login avatarUrl(size: 56) url } }\ncommits(first: 1) { totalCount }"
);

/// The displayed summary. Write preflights read only [`FIELDS`].
pub(super) fn read_fields() -> String {
    format!("{FIELDS}\n{}", metadata::SUMMARY_FIELDS)
}

/// The standalone Swift summary projection. The commit connection supplies
/// its count only. Review requests are the inline first page.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerSummary {
    pub id: Option<String>,
    pub locked: Option<bool>,
    pub is_archived: Option<bool>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub viewer_can_close: Option<bool>,
    pub viewer_can_reopen: Option<bool>,
    pub title: String,
    pub body: String,
    pub body_html: Option<String>,
    pub state: String,
    pub is_draft: bool,
    pub author: Option<ViewerActor>,
    pub created_at: SystemTime,
    pub head_ref_name: String,
    pub base_ref_name: String,
    pub additions: i64,
    pub deletions: i64,
    pub changed_files: Option<i64>,
    pub mergeable: String,
    pub review_decision: Option<String>,
    pub base_ref_oid: Option<String>,
    pub head_ref_oid: Option<String>,
    pub merge_state_status: Option<String>,
    pub is_merge_queue_enabled: Option<bool>,
    pub viewer_can_merge_as_admin: Option<bool>,
    pub viewer_can_enable_auto_merge: Option<bool>,
    pub viewer_can_disable_auto_merge: Option<bool>,
    pub repository: Option<ViewerMergeRepository>,
    pub auto_merge_method: Option<ViewerMergeMethod>,
    pub review_requests: Option<ViewerConnection<ViewerReviewRequest>>,
    pub commit_count: Option<i64>,
    pub metadata: ViewerMetadata,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerMergeRepository {
    pub merge_commit_allowed: bool,
    pub squash_merge_allowed: bool,
    pub rebase_merge_allowed: bool,
    pub auto_merge_allowed: bool,
    pub viewer_permission: Option<String>,
    /// GitHub makes everything in an archived repository read-only. Absent when
    /// the query did not ask.
    pub is_archived: Option<bool>,
}

impl ViewerMergeRepository {
    pub fn can_triage(&self) -> bool {
        self.can_write()
            || self.is_archived != Some(true)
                && matches!(
                    self.viewer_permission.as_deref(),
                    Some("TRIAGE" | "MODERATE")
                )
    }

    pub fn can_write(&self) -> bool {
        self.is_archived != Some(true)
            && matches!(
                self.viewer_permission.as_deref(),
                Some("WRITE" | "MAINTAIN" | "ADMIN")
            )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerMergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl ViewerMergeMethod {
    fn decode(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "MERGE" => Some(Self::Merge),
            "SQUASH" => Some(Self::Squash),
            "REBASE" => Some(Self::Rebase),
            _ => None,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReviewRequest {
    pub id: String,
    pub requested_reviewer: Option<ViewerReviewer>,
    pub is_team: bool,
    /// Present when the query asked for team details.
    pub team: Option<ViewerTeam>,
    pub as_code_owner: Option<bool>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerTeam {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub avatar_url: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReviewer {
    pub id: String,
    pub name: Option<String>,
    pub actor: ViewerActor,
}

pub(crate) fn decode(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerSummary, ViewerReadError> {
    let commits = field(pr, "commits", object)?;
    let author = optional(pr, "author", object)?
        .map(|value| actor(value, fields))
        .transpose()?;
    let review_requests = optional(pr, "reviewRequests", object)?
        .map(|value| decode_review_requests(value, fields))
        .transpose()?;
    Ok(ViewerSummary {
        id: optional(pr, "id", string)?,
        locked: optional(pr, "locked", Value::as_bool)?,
        is_archived: optional(pr, "isArchived", Value::as_bool)?,
        viewer_did_author: optional(pr, "viewerDidAuthor", Value::as_bool)?,
        viewer_can_update: optional(pr, "viewerCanUpdate", Value::as_bool)?,
        viewer_can_close: optional(pr, "viewerCanClose", Value::as_bool)?,
        viewer_can_reopen: optional(pr, "viewerCanReopen", Value::as_bool)?,
        title: field(pr, "title", string)?,
        body: field(pr, "body", string)?,
        body_html: optional(pr, "bodyHTML", string)?,
        state: field(pr, "state", string)?,
        is_draft: field(pr, "isDraft", Value::as_bool)?,
        author,
        created_at: field(pr, "createdAt", |value| fields.date(value.as_str()?))?,
        head_ref_name: field(pr, "headRefName", string)?,
        base_ref_name: field(pr, "baseRefName", string)?,
        additions: field(pr, "additions", swift_integer)?,
        deletions: field(pr, "deletions", swift_integer)?,
        changed_files: optional(pr, "changedFiles", swift_integer)?,
        mergeable: field(pr, "mergeable", string)?,
        review_decision: optional(pr, "reviewDecision", string)?,
        base_ref_oid: optional(pr, "baseRefOid", string)?,
        head_ref_oid: optional(pr, "headRefOid", string)?,
        merge_state_status: optional(pr, "mergeStateStatus", string)?,
        is_merge_queue_enabled: optional(pr, "isMergeQueueEnabled", Value::as_bool)?,
        viewer_can_merge_as_admin: optional(pr, "viewerCanMergeAsAdmin", Value::as_bool)?,
        viewer_can_enable_auto_merge: optional(pr, "viewerCanEnableAutoMerge", Value::as_bool)?,
        viewer_can_disable_auto_merge: optional(pr, "viewerCanDisableAutoMerge", Value::as_bool)?,
        repository: merge_repository(pr)?,
        auto_merge_method: auto_merge_method(pr)?,
        review_requests,
        commit_count: optional(commits, "totalCount", swift_integer)?,
        metadata: metadata::decode(pr, fields)?,
    })
}

pub(crate) fn merge_repository(
    pr: &Value,
) -> Result<Option<ViewerMergeRepository>, ViewerReadError> {
    optional(pr, "repository", object)?
        .map(repository)
        .transpose()
}

pub(crate) fn auto_merge_method(pr: &Value) -> Result<Option<ViewerMergeMethod>, ViewerReadError> {
    optional(pr, "autoMergeRequest", object)?
        .map(|value| field(value, "mergeMethod", ViewerMergeMethod::decode))
        .transpose()
}

fn repository(value: &Value) -> Result<ViewerMergeRepository, ViewerReadError> {
    Ok(ViewerMergeRepository {
        merge_commit_allowed: field(value, "mergeCommitAllowed", Value::as_bool)?,
        squash_merge_allowed: field(value, "squashMergeAllowed", Value::as_bool)?,
        rebase_merge_allowed: field(value, "rebaseMergeAllowed", Value::as_bool)?,
        auto_merge_allowed: field(value, "autoMergeAllowed", Value::as_bool)?,
        viewer_permission: optional(value, "viewerPermission", string)?,
        is_archived: optional(value, "isArchived", Value::as_bool)?,
    })
}

pub(crate) fn decode_review_requests(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerReviewRequest>, ViewerReadError> {
    connection(value, 100, |node| review_request(node, fields))
}

fn review_request(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerReviewRequest, ViewerReadError> {
    let id = field(value, "id", string)?;
    let mut is_team = false;
    let mut requested_team = None;
    let requested_reviewer = if let Some(reviewer) = optional(value, "requestedReviewer", object)? {
        is_team = optional(reviewer, "__typename", Value::as_str)? == Some("Team");
        if is_team {
            if reviewer.get("id").is_some() {
                requested_team = Some(ViewerTeam {
                    id: field(reviewer, "id", string)?,
                    name: field(reviewer, "teamName", string)?,
                    slug: field(reviewer, "slug", string)?,
                    avatar_url: optional(reviewer, "teamAvatarUrl", |value| {
                        fields.url(value.as_str()?)
                    })?,
                    url: optional(reviewer, "url", |value| fields.url(value.as_str()?))?,
                });
            }
            None
        } else {
            Some(decode_reviewer(reviewer, fields)?)
        }
    } else {
        None
    };
    Ok(ViewerReviewRequest {
        id,
        requested_reviewer,
        is_team,
        team: requested_team,
        as_code_owner: optional(value, "asCodeOwner", Value::as_bool)?,
    })
}

pub(super) fn decode_reviewer(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerReviewer, ViewerReadError> {
    Ok(ViewerReviewer {
        id: field(value, "id", string)?,
        name: optional(value, "name", string)?,
        actor: actor(value, fields)?,
    })
}
