//! Assignees, labels, milestone, linked issues and review requests with teams.

use super::summary::{decode_review_requests, decode_reviewer};
use super::{ViewerConnection, ViewerReviewRequest, ViewerReviewer, connection};
use crate::dashboard_details::DetailFields;
use crate::json::{Value, swift_integer};
use crate::viewer::ViewerReadError;
use crate::viewer::http::{field, object, optional, string};
use std::time::SystemTime;

/// The editable metadata, shared by the summary, write preflights and mutation payloads.
/// Assigned actors include bots, which `assignees` leaves out. An organization
/// has no fields here, because they could need the read:org scope.
macro_rules! metadata_fields {
    () => {
        "assignees: assignedActors(first: 100) {
  nodes {
    ... on User { id login name avatarUrl(size: 56) url }
    ... on Bot { id login avatarUrl(size: 56) url }
    ... on Mannequin { id login avatarUrl(size: 56) url }
  }
  pageInfo { hasNextPage endCursor }
}
labels(first: 100) { nodes { id name color description } pageInfo { hasNextPage endCursor } }
milestone { id number title url dueOn progressPercentage }"
    };
}
pub(crate) use metadata_fields;

pub(super) const SUMMARY_FIELDS: &str = concat!(
    "viewerCanAssign viewerCanLabel repository { isArchived }\n",
    metadata_fields!(),
    "
closingIssuesReferences(first: 50) { nodes { id number title url state } pageInfo { hasNextPage endCursor } }
reviewRequests(first: 100) { nodes { asCodeOwner } }
timelineCommits: timelineItems(itemTypes: [PULL_REQUEST_COMMIT]) { filteredCount }
timelineRefChanges: timelineItems(itemTypes: [BASE_REF_CHANGED_EVENT, AUTOMATIC_BASE_CHANGE_SUCCEEDED_EVENT, HEAD_REF_FORCE_PUSHED_EVENT, BASE_REF_FORCE_PUSHED_EVENT]) { filteredCount }
timelineComments: timelineItems(itemTypes: [ISSUE_COMMENT, PULL_REQUEST_REVIEW]) { filteredCount }"
);

/// Team fields need the read:org scope, so the summary leaves them out. The
/// aliases keep the nullability of a team apart from that of an account.
pub(crate) const REVIEW_REQUEST_FIELDS: &str = "id
reviewRequests(first: 100) {
  pageInfo { hasNextPage endCursor }
  nodes { id asCodeOwner requestedReviewer {
    __typename
    ... on User { id login name avatarUrl(size: 56) url }
    ... on Bot { id login avatarUrl(size: 56) url }
    ... on Mannequin { id login avatarUrl(size: 56) url }
    ... on Team { id teamName: name slug teamAvatarUrl: avatarUrl(size: 56) url }
  } }
}";

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerLabel {
    pub id: String,
    pub name: String,
    pub color: String,
    pub description: Option<String>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerMilestone {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub due_on: Option<SystemTime>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct ViewerLinkedIssue {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub url: String,
    pub state: String,
}

/// The summary's metadata. Write preflights that reuse the summary leave it empty.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct ViewerMetadata {
    pub viewer_can_assign: Option<bool>,
    pub viewer_can_label: Option<bool>,
    pub assignees: Option<ViewerConnection<ViewerReviewer>>,
    pub labels: Option<ViewerConnection<ViewerLabel>>,
    pub milestone: Option<ViewerMilestone>,
    pub closing_issues: Option<ViewerConnection<ViewerLinkedIssue>>,
    pub commit_count: Option<i64>,
    pub ref_change_count: Option<i64>,
    pub comment_count: Option<i64>,
}

/// The review requests with team details.
#[derive(Debug, Eq, PartialEq)]
pub struct ViewerReviewRequests {
    pub id: String,
    pub review_requests: ViewerConnection<ViewerReviewRequest>,
}

pub(crate) fn decode(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerMetadata, ViewerReadError> {
    let count = |name| {
        optional(pr, name, object)?
            .map(|value| field(value, "filteredCount", swift_integer))
            .transpose()
    };
    Ok(ViewerMetadata {
        viewer_can_assign: optional(pr, "viewerCanAssign", Value::as_bool)?,
        viewer_can_label: optional(pr, "viewerCanLabel", Value::as_bool)?,
        assignees: optional(pr, "assignees", object)?
            .map(|value| connection(value, 100, |node| decode_reviewer(node, fields)))
            .transpose()?,
        labels: optional(pr, "labels", object)?
            .map(|value| connection(value, 100, label))
            .transpose()?,
        milestone: optional(pr, "milestone", object)?
            .map(|value| milestone(value, fields))
            .transpose()?,
        closing_issues: optional(pr, "closingIssuesReferences", object)?
            .map(|value| connection(value, 50, |node| linked_issue(node, fields)))
            .transpose()?,
        commit_count: count("timelineCommits")?,
        ref_change_count: count("timelineRefChanges")?,
        comment_count: count("timelineComments")?,
    })
}

pub(super) fn label(value: &Value) -> Result<ViewerLabel, ViewerReadError> {
    Ok(ViewerLabel {
        id: field(value, "id", string)?,
        name: field(value, "name", string)?,
        color: field(value, "color", string)?,
        description: optional(value, "description", string)?,
    })
}

pub(super) fn milestone(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerMilestone, ViewerReadError> {
    // The host decodes the fraction. This only proves that it is a number.
    field(value, "progressPercentage", |value| {
        matches!(value, Value::Number(_)).then_some(())
    })?;
    Ok(ViewerMilestone {
        id: field(value, "id", string)?,
        number: field(value, "number", swift_integer)?,
        title: field(value, "title", string)?,
        url: field(value, "url", |value| fields.url(value.as_str()?))?,
        due_on: optional(value, "dueOn", |value| fields.date(value.as_str()?))?,
    })
}

fn linked_issue(
    value: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerLinkedIssue, ViewerReadError> {
    Ok(ViewerLinkedIssue {
        id: field(value, "id", string)?,
        number: field(value, "number", swift_integer)?,
        title: field(value, "title", string)?,
        url: field(value, "url", |value| fields.url(value.as_str()?))?,
        state: field(value, "state", string)?,
    })
}

pub(crate) fn decode_requests(
    pr: &Value,
    fields: &impl DetailFields,
) -> Result<ViewerReviewRequests, ViewerReadError> {
    Ok(ViewerReviewRequests {
        id: field(pr, "id", string)?,
        review_requests: decode_review_requests(field(pr, "reviewRequests", object)?, fields)?,
    })
}
