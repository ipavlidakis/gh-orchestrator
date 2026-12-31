use super::{
    ViewerActor, ViewerConnection, ViewerReaction, actor, connection, reaction::decode_reactions,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, swift_integer};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional, string};
use std::time::SystemTime;

pub(super) const FIELDS: &str = "timelineItems(first: 50, after: $after, itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW, PULL_REQUEST_COMMIT, MERGED_EVENT, CLOSED_EVENT, REOPENED_EVENT, READY_FOR_REVIEW_EVENT, CONVERT_TO_DRAFT_EVENT, BASE_REF_CHANGED_EVENT, AUTOMATIC_BASE_CHANGE_SUCCEEDED_EVENT, HEAD_REF_FORCE_PUSHED_EVENT, BASE_REF_FORCE_PUSHED_EVENT]) {
  pageInfo { hasNextPage endCursor }
  nodes {
    __typename
  ... on IssueComment { id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } authorAssociation viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } } viewerDidAuthor viewerCanDelete viewerCanUpdate lastEditedAt }
    ... on PullRequestReview { id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } authorAssociation viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } } submittedAt state comments { totalCount } viewerCanUpdate lastEditedAt }
    ... on PullRequestCommit { commit { oid messageHeadline committedDate url author { name avatarUrl(size: 56) user { login avatarUrl(size: 56) url } } } }
    ... on MergedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ClosedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ReopenedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ReadyForReviewEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ConvertToDraftEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on BaseRefChangedEvent { id createdAt actor { login avatarUrl(size: 56) url } before: previousRefName after: currentRefName }
    ... on AutomaticBaseChangeSucceededEvent { id createdAt actor { login avatarUrl(size: 56) url } before: oldBase after: newBase }
    ... on HeadRefForcePushedEvent { id createdAt actor { login avatarUrl(size: 56) url } beforeCommit { oid } afterCommit { oid } }
    ... on BaseRefForcePushedEvent { id createdAt actor { login avatarUrl(size: 56) url } beforeCommit { oid } afterCommit { oid } }
  }
}";

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerActivity {
    pub id: String,
    pub kind: String,
    pub body: String,
    pub body_html: Option<String>,
    pub url: Option<String>,
    pub created_at: SystemTime,
    pub author: Option<ViewerActor>,
    pub state: Option<String>,
    pub review_comment_count: Option<i64>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_delete: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub last_edited_at: Option<SystemTime>,
    pub viewer_can_react: Option<bool>,
    pub reaction_groups: Option<Vec<ViewerReaction>>,
    /// The old and new branch names of a base change, or the old and new
    /// commits of a force push. GitHub can drop a commit that nothing refers to.
    pub before: Option<String>,
    pub after: Option<String>,
}

impl ViewerActivity {
    pub fn can_edit(&self) -> bool {
        matches!(self.kind.as_str(), "IssueComment" | "PullRequestReview")
            && self.viewer_can_update == Some(true)
    }

    pub fn can_delete(&self) -> bool {
        self.kind == "IssueComment"
            && self.viewer_did_author == Some(true)
            && self.viewer_can_delete == Some(true)
    }
}

pub(super) fn decode(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerActivity>, ViewerReadError> {
    connection(field(pr, "timelineItems", object)?, 50, |node| {
        decode_activity(node, fields)
    })
}

pub(crate) fn decode_activity(
    node: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerActivity, ViewerReadError> {
    let date = |value: &Value| fields.date(value.as_str()?);
    let url = |value: &Value| fields.url(value.as_str()?);
    let kind = field(node, "__typename", string)?;
    let (id, body, created_at, url, author) =
        if let Some(commit) = optional(node, "commit", object)? {
            (
                field(commit, "oid", string)?,
                field(commit, "messageHeadline", string)?,
                field(commit, "committedDate", date)?,
                Some(field(commit, "url", url)?),
                optional(commit, "author", object)?
                    .map(|value| git_actor(value, fields))
                    .transpose()?
                    .flatten(),
            )
        } else {
            let created_at = match optional(node, "submittedAt", date)? {
                Some(submitted) => submitted,
                None => field(node, "createdAt", date)?,
            };
            let author = match optional(node, "author", object)? {
                Some(author) => Some(actor(author, fields)?),
                None => optional(node, "actor", object)?
                    .map(|value| actor(value, fields))
                    .transpose()?,
            };
            (
                field(node, "id", string)?,
                optional(node, "body", string)?.unwrap_or_default(),
                created_at,
                optional(node, "url", url)?,
                author,
            )
        };
    let review_comment_count = optional(node, "comments", object)?
        .map(|value| field(value, "totalCount", swift_integer))
        .transpose()?;
    Ok(ViewerActivity {
        id,
        kind,
        body,
        body_html: optional(node, "bodyHTML", string)?,
        url,
        created_at,
        author,
        state: optional(node, "state", string)?,
        review_comment_count,
        viewer_did_author: optional(node, "viewerDidAuthor", Value::as_bool)?,
        viewer_can_delete: optional(node, "viewerCanDelete", Value::as_bool)?,
        viewer_can_update: optional(node, "viewerCanUpdate", Value::as_bool)?,
        last_edited_at: optional(node, "lastEditedAt", date)?,
        viewer_can_react: optional(node, "viewerCanReact", Value::as_bool)?,
        reaction_groups: decode_reactions(node)?,
        before: ref_change(node, "before", "beforeCommit")?,
        after: ref_change(node, "after", "afterCommit")?,
    })
}

fn ref_change(
    node: &Value,
    name: &'static str,
    commit: &'static str,
) -> Result<Option<String>, ViewerReadError> {
    match optional(node, commit, object)? {
        Some(commit) => field(commit, "oid", string).map(Some),
        None => optional(node, name, string),
    }
}

fn git_actor(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<Option<ViewerActor>, ViewerReadError> {
    let name = optional(value, "name", string)?;
    let avatar_url = optional(value, "avatarUrl", |value| fields.url(value.as_str()?))?;
    if let Some(user) = optional(value, "user", object)? {
        return actor(user, fields).map(Some);
    }
    Ok(name.map(|login| ViewerActor {
        login,
        avatar_url,
        url: None,
    }))
}
