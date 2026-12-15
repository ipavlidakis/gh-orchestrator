use super::{
    ViewerActor, ViewerConnection, ViewerReaction, actor, connection, reaction::decode_reactions,
};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string, swift_integer};
use crate::reads::ReadRequest;
use crate::viewer::http::{field, graphql_data, object, optional, string};
use crate::viewer::{ViewerEndpoints, ViewerReadError};
use std::sync::Arc;
use std::time::SystemTime;

// The same comment selection appears in both Swift requests.
macro_rules! comment_fields {
    () => {
        "id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } } viewerDidAuthor viewerCanDelete viewerCanUpdate lastEditedAt pullRequestReview { id }"
    };
}

pub(super) const FIELDS: &str = concat!(
    "reviewThreads(first: 25, after: $after) {
  pageInfo { hasNextPage endCursor }
  nodes { id path line diffSide startLine startDiffSide originalLine isResolved isOutdated viewerCanReply viewerCanResolve viewerCanUnresolve comments(first: 20) {
    pageInfo { hasNextPage endCursor }
    nodes { ",
    comment_fields!(),
    " }
  } }
}"
);

const REPLIES_QUERY: &str = concat!(
    "query PRReplies($id: ID!, $after: String) {
  node(id: $id) { ... on PullRequestReviewThread {
    comments(first: 50, after: $after) {
      pageInfo { hasNextPage endCursor }
      nodes { ",
    comment_fields!(),
    " }
    }
  } }
}"
);

/// Identifies a thread admitted by a specific viewer. A thread with the same
/// GitHub node ID in another viewer or after retirement has a different reference.
#[derive(Clone, Debug)]
pub struct ViewerThreadReference(Arc<str>);

impl ViewerThreadReference {
    pub fn id(&self) -> &str {
        &self.0
    }
}

impl PartialEq for ViewerThreadReference {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ViewerThreadReference {}

/// Inline review location and permissions, with the first page of comments.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReviewThread {
    pub reference: ViewerThreadReference,
    pub path: String,
    pub line: Option<i64>,
    pub diff_side: Option<String>,
    pub start_line: Option<i64>,
    pub start_diff_side: Option<String>,
    pub original_line: Option<i64>,
    pub is_resolved: bool,
    pub is_outdated: bool,
    pub viewer_can_reply: Option<bool>,
    pub viewer_can_resolve: Option<bool>,
    pub viewer_can_unresolve: Option<bool>,
    pub comments: ViewerConnection<ViewerReviewComment>,
}

/// Review comment and its author, review, edit and reaction metadata.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReviewComment {
    pub id: String,
    pub body: String,
    pub body_html: Option<String>,
    pub url: String,
    pub created_at: SystemTime,
    pub author: Option<ViewerActor>,
    pub review_id: Option<String>,
    pub pull_request_id: Option<String>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_delete: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub last_edited_at: Option<SystemTime>,
    pub viewer_can_react: Option<bool>,
    pub reaction_groups: Option<Vec<ViewerReaction>>,
}

impl ViewerReviewComment {
    pub fn can_delete(&self) -> bool {
        self.viewer_did_author == Some(true) && self.viewer_can_delete == Some(true)
    }
}

pub(super) fn decode_threads(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerReviewThread>, ViewerReadError> {
    connection(field(pr, "reviewThreads", object)?, 25, |node| {
        let id = field(node, "id", Value::as_str)?;
        if id.is_empty() {
            return Err(ViewerReadError::InvalidField("id"));
        }
        Ok(ViewerReviewThread {
            reference: ViewerThreadReference(Arc::from(id)),
            path: field(node, "path", string)?,
            line: optional(node, "line", swift_integer)?,
            diff_side: optional(node, "diffSide", string)?,
            start_line: optional(node, "startLine", swift_integer)?,
            start_diff_side: optional(node, "startDiffSide", string)?,
            original_line: optional(node, "originalLine", swift_integer)?,
            is_resolved: field(node, "isResolved", Value::as_bool)?,
            is_outdated: field(node, "isOutdated", Value::as_bool)?,
            viewer_can_reply: optional(node, "viewerCanReply", Value::as_bool)?,
            viewer_can_resolve: optional(node, "viewerCanResolve", Value::as_bool)?,
            viewer_can_unresolve: optional(node, "viewerCanUnresolve", Value::as_bool)?,
            comments: connection(field(node, "comments", object)?, 20, |comment| {
                decode_comment(comment, fields)
            })?,
        })
    })
}

pub(super) fn replies_request(
    endpoints: &ViewerEndpoints,
    thread: &ViewerThreadReference,
    after: Option<&str>,
) -> ReadRequest {
    endpoints.graphql_with_cursor("reviewThreadReplies", REPLIES_QUERY, after, |body| {
        body.push_str("\"id\":");
        append_json_string(body, thread.id());
    })
}

pub(super) fn decode_replies(
    bytes: &[u8],
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerReviewComment>, ViewerReadError> {
    graphql_data(bytes, |data| {
        let thread = optional(data, "node", object)?.ok_or(ViewerReadError::MissingPullRequest)?;
        connection(field(thread, "comments", object)?, 50, |comment| {
            decode_comment(comment, fields)
        })
    })
}

fn decode_comment(
    node: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerReviewComment, ViewerReadError> {
    Ok(ViewerReviewComment {
        id: field(node, "id", string)?,
        body: field(node, "body", string)?,
        body_html: optional(node, "bodyHTML", string)?,
        url: field(node, "url", |value| fields.url(value.as_str()?))?,
        created_at: field(node, "createdAt", |value| fields.date(value.as_str()?))?,
        author: optional(node, "author", object)?
            .map(|value| actor(value, fields))
            .transpose()?,
        review_id: optional(node, "pullRequestReview", object)?
            .map(|value| field(value, "id", string))
            .transpose()?,
        pull_request_id: optional(node, "pullRequest", object)?
            .map(|value| field(value, "id", string))
            .transpose()?,
        viewer_did_author: optional(node, "viewerDidAuthor", Value::as_bool)?,
        viewer_can_delete: optional(node, "viewerCanDelete", Value::as_bool)?,
        viewer_can_update: optional(node, "viewerCanUpdate", Value::as_bool)?,
        last_edited_at: optional(node, "lastEditedAt", |value| fields.date(value.as_str()?))?,
        viewer_can_react: optional(node, "viewerCanReact", Value::as_bool)?,
        reaction_groups: decode_reactions(node)?,
    })
}
