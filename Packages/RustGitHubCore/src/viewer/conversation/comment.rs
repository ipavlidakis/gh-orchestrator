use super::{ViewerActor, ViewerReaction, actor, reaction::decode_reactions};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, append_json_string};
use crate::reads::ReadRequest;
use crate::viewer::http::{
    field, graphql_data, matches_graphql_variables, object, optional, string,
};
use crate::viewer::{ViewerEndpoints, ViewerError, ViewerReadError};
use std::time::SystemTime;

macro_rules! comment_fields {
    () => {
        "id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } authorAssociation viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } }"
    };
}

macro_rules! issue_comment_fields {
    () => {
        concat!(
            $crate::viewer::comment_fields!(),
            " viewerDidAuthor viewerCanDelete viewerCanUpdate lastEditedAt"
        )
    };
}

macro_rules! review_comment_fields {
    () => {
        concat!(
            $crate::viewer::conversation::comment::issue_comment_fields!(),
            " pullRequestReview { id }"
        )
    };
}

pub(crate) use comment_fields;
pub(super) use issue_comment_fields;
pub(super) use review_comment_fields;

pub(super) const OPERATION: &str = "pullRequestCommentEditPreflight";

/// An exact comment node and the pull request node it belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerCommentTarget {
    pub id: String,
    pub pull_request_id: String,
    pub kind: ViewerCommentKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerCommentKind {
    Issue,
    Review,
    /// The body of a review itself.
    ReviewBody,
}

impl ViewerCommentKind {
    pub(crate) fn fragment(self) -> &'static str {
        match self {
            Self::Issue => "IssueComment",
            Self::Review => "PullRequestReviewComment",
            Self::ReviewBody => "PullRequestReview",
        }
    }

    pub(crate) fn fields(self) -> &'static str {
        match self {
            Self::Issue => issue_comment_fields!(),
            Self::Review => review_comment_fields!(),
            // No delete authority: the app does not delete a review.
            Self::ReviewBody => concat!(comment_fields!(), " viewerCanUpdate lastEditedAt"),
        }
    }
}

/// A comment's exact Markdown bytes and reported edit timestamp.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerCommentVersion<'a> {
    pub body: &'a str,
    pub last_edited_at: Option<SystemTime>,
}

/// A comment and its author, review, edit and reaction metadata.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerComment {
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

impl ViewerComment {
    pub fn can_delete(&self) -> bool {
        self.viewer_did_author == Some(true) && self.viewer_can_delete == Some(true)
    }

    pub fn edit_version(&self) -> ViewerCommentVersion<'_> {
        ViewerCommentVersion {
            body: &self.body,
            last_edited_at: self.last_edited_at,
        }
    }
}

pub(super) fn request(endpoints: &ViewerEndpoints, target: &ViewerCommentTarget) -> ReadRequest {
    let kind = target.kind.fragment();
    let fields = target.kind.fields();
    let query = format!(
        "query PREditableComment($id: ID!) {{\n  node(id: $id) {{ ... on {kind} {{ {fields} pullRequest {{ id }} }} }}\n}}"
    );
    endpoints.graphql_with_cursor(OPERATION, &query, None, |body| {
        body.push_str("\"id\":");
        append_json_string(body, &target.id);
    })
}

pub(super) fn matches(request: &ReadRequest, id: &str) -> bool {
    matches_graphql_variables(request, OPERATION, |variables| {
        variables.get("id").and_then(Value::as_str) == Some(id)
    })
}

pub(super) fn decode_target(
    bytes: &[u8],
    target: &ViewerCommentTarget,
    fields: &impl DetailFields,
) -> Result<ViewerComment, ViewerReadError> {
    graphql_data(bytes, |data| {
        let node = optional(data, "node", object)?.ok_or(ViewerError::UnavailableComment)?;
        // An unmatched GraphQL fragment returns an empty object. The pinned
        // Swift query does not request __typename.
        if node.get("id").is_none()
            || optional(node, "__typename", Value::as_str)?
                .is_some_and(|kind| kind != target.kind.fragment())
        {
            return Err(ViewerError::UnavailableComment.into());
        }
        let comment = decode_comment(node, fields)?;
        if comment.id != target.id
            || comment.pull_request_id.as_deref() != Some(target.pull_request_id.as_str())
        {
            return Err(ViewerError::UnavailableComment.into());
        }
        Ok(comment)
    })
}

pub(crate) fn decode_comment(
    node: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerComment, ViewerReadError> {
    Ok(ViewerComment {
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
