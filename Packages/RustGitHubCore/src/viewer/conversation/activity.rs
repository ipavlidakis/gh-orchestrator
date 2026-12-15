use super::{ViewerActor, ViewerConnection, actor, connection};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, swift_integer};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional, string};
use std::time::SystemTime;

pub(super) const FIELDS: &str = "timelineItems(first: 50, after: $after, itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW, PULL_REQUEST_COMMIT, MERGED_EVENT, CLOSED_EVENT, REOPENED_EVENT, READY_FOR_REVIEW_EVENT, CONVERT_TO_DRAFT_EVENT]) {
  pageInfo { hasNextPage endCursor }
  nodes {
    __typename
  ... on IssueComment { id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } } viewerDidAuthor viewerCanDelete viewerCanUpdate lastEditedAt }
    ... on PullRequestReview { id body bodyHTML url createdAt author { login avatarUrl(size: 56) url } viewerCanReact reactionGroups { content viewerHasReacted reactors { totalCount } } submittedAt state comments { totalCount } }
    ... on PullRequestCommit { commit { oid messageHeadline committedDate url author { name avatarUrl(size: 56) user { login avatarUrl(size: 56) url } } } }
    ... on MergedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ClosedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ReopenedEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ReadyForReviewEvent { id createdAt actor { login avatarUrl(size: 56) url } }
    ... on ConvertToDraftEvent { id createdAt actor { login avatarUrl(size: 56) url } }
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
}

impl ViewerActivity {
    pub fn can_edit(&self) -> bool {
        self.kind == "IssueComment" && self.viewer_can_update == Some(true)
    }

    pub fn can_delete(&self) -> bool {
        self.kind == "IssueComment"
            && self.viewer_did_author == Some(true)
            && self.viewer_can_delete == Some(true)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReaction {
    pub content: ViewerReactionContent,
    pub viewer_has_reacted: bool,
    pub total_count: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewerReactionContent {
    ThumbsUp,
    ThumbsDown,
    Laugh,
    Hooray,
    Confused,
    Heart,
    Rocket,
    Eyes,
}

impl ViewerReactionContent {
    fn decode(value: &Value) -> Option<Self> {
        match value.as_str()? {
            "THUMBS_UP" => Some(Self::ThumbsUp),
            "THUMBS_DOWN" => Some(Self::ThumbsDown),
            "LAUGH" => Some(Self::Laugh),
            "HOORAY" => Some(Self::Hooray),
            "CONFUSED" => Some(Self::Confused),
            "HEART" => Some(Self::Heart),
            "ROCKET" => Some(Self::Rocket),
            "EYES" => Some(Self::Eyes),
            _ => None,
        }
    }
}

pub(super) fn decode(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerConnection<ViewerActivity>, ViewerReadError> {
    connection(field(pr, "timelineItems", object)?, 50, |node| {
        entry(node, fields)
    })
}

fn entry(node: &Value, fields: &impl DetailFields) -> Result<ViewerActivity, ViewerReadError> {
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
    let reaction_groups = optional(node, "reactionGroups", Value::as_array)?
        .map(|groups| groups.iter().map(reaction).collect::<Result<_, _>>())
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
        reaction_groups,
    })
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

fn reaction(value: &Value) -> Result<ViewerReaction, ViewerReadError> {
    Ok(ViewerReaction {
        content: field(value, "content", ViewerReactionContent::decode)?,
        viewer_has_reacted: field(value, "viewerHasReacted", Value::as_bool)?,
        total_count: field(
            field(value, "reactors", object)?,
            "totalCount",
            swift_integer,
        )?,
    })
}
