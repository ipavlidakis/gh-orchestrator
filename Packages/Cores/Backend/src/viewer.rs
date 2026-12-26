mod read_failure;
pub(crate) use read_failure::read_failure;

use gh_models::dashboard::PullRequestAddress;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

pub fn address(address: &PullRequestAddress) -> Value {
    json!({
        "owner": address.repository.owner(),
        "repository": address.repository.name(),
        "number": address.number
    })
}

pub fn request(address: &PullRequestAddress, tag: &str, fields: Value) -> Value {
    json!({"read":{"_0":{"viewer":{"_0":{
        "address": self::address(address),
        "operation": {tag: fields}
    }}}}})
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub nodes: Vec<T>,
    pub page_info: PageInfo,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub login: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub author: Option<Actor>,
    pub head_ref_name: String,
    pub base_ref_name: String,
    pub head_ref_oid: Option<String>,
    pub base_ref_oid: Option<String>,
    pub state: String,
    pub is_draft: bool,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: Option<u32>,
    pub mergeable: String,
    pub review_decision: Option<String>,
    pub review_requests: Option<Page<ReviewRequest>>,
    pub is_archived: Option<bool>,
    pub locked: Option<bool>,
    pub viewer_did_author: Option<bool>,
    pub repository: Option<ReviewRepository>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequest {
    pub id: String,
    pub requested_reviewer: Option<RequestedReviewer>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct RequestedReviewer {
    pub login: Option<String>,
    #[serde(rename = "__typename")]
    pub kind: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRepository {
    pub viewer_permission: Option<String>,
}

impl Summary {
    pub fn revision(&self) -> Option<Revision> {
        Some(Revision {
            id: self.id.clone()?,
            base_ref_oid: self.base_ref_oid.clone()?,
            head_ref_oid: self.head_ref_oid.clone()?,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: String,
    // The signed Swift DTO encodes PRActivity with this GraphQL key.
    #[serde(alias = "__typename")]
    pub kind: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub url: Option<String>,
    pub created_at: f64,
    pub author: Option<Actor>,
    pub state: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub url: String,
    pub created_at: f64,
    pub author: Option<Actor>,
    pub pull_request_review: Option<Review>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Review {
    pub id: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: String,
    pub path: String,
    pub line: Option<u32>,
    pub diff_side: Option<String>,
    pub start_line: Option<u32>,
    pub start_diff_side: Option<String>,
    pub original_line: Option<u32>,
    pub is_resolved: bool,
    pub is_outdated: bool,
    pub viewer_can_reply: Option<bool>,
    pub viewer_can_resolve: Option<bool>,
    pub viewer_can_unresolve: Option<bool>,
    pub comments: Page<Comment>,
}

/// Signed v2 viewer Checks slot input. Keep the scope-issued reference and
/// head together; #187 can attach the Actions presenter to this same slot.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecksPage {
    pub head_ref_oid: Option<String>,
    pub rollup_state: Option<String>,
    pub checks: Page<Check>,
    pub actions_reference: Option<ActionsReference>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub id: Option<String>,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
    pub check_suite: Option<CheckSuite>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CheckSuite {
    pub app: Option<CheckApp>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CheckApp {
    pub slug: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Address {
    pub owner: String,
    pub repository: String,
    pub number: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionsReference {
    pub incarnation: Uuid,
    pub generation: Generation,
    pub scope: CheckScope,
    pub id: Uuid,
    pub address: Address,
    pub head: String,
    pub base: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct Generation {
    pub account: Uuid,
    pub configuration: Uuid,
    pub epoch: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckScope {
    PullRequest(PullRequestScope),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct PullRequestScope {
    #[serde(rename = "_0")]
    pub address: Address,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    pub id: String,
    pub base_ref_oid: String,
    pub head_ref_oid: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    #[serde(flatten)]
    pub revision: Revision,
    pub changed_files: usize,
    pub files: Page<File>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub path: String,
    pub additions: u32,
    pub deletions: u32,
    pub change_type: String,
    pub viewer_viewed_state: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct PatchPage {
    pub id: Uuid,
    pub number: usize,
    pub revision: Revision,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchChunk {
    pub page: PatchPage,
    pub bytes: String,
    pub next_offset: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Patch {
    pub filename: String,
    pub previous_filename: Option<String>,
    pub sha: String,
    pub patch: Option<String>,
    pub unavailable: Option<String>,
}

pub fn patch_bytes(encoded: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    if encoded.is_empty()
        || encoded.len() > 65_536usize.div_ceil(3) * 4
        || !encoded.len().is_multiple_of(4)
    {
        return None;
    }
    let mut decoded = Vec::with_capacity(encoded.len() / 4 * 3);
    let mut chunks = encoded.as_bytes().as_chunks::<4>().0.iter().peekable();
    while let Some(group) = chunks.next() {
        let padded = group.iter().rev().take_while(|byte| **byte == b'=').count();
        if padded > 2 || (padded > 0 && chunks.peek().is_some()) {
            return None;
        }
        let mut word = 0u32;
        for (index, byte) in group.iter().enumerate() {
            let code = if index < 4 - padded {
                ALPHABET.iter().position(|candidate| candidate == byte)? as u32
            } else {
                0
            };
            word = (word << 6) | code;
        }
        decoded.extend_from_slice(&word.to_be_bytes()[1..4 - padded]);
    }
    (decoded.len() <= 65_536).then_some(decoded)
}

pub enum WriteFailure {
    Uncertain,
    InvalidReceipt,
    Rejected { message: String, stale_diff: bool },
}

pub fn write_failure(value: Option<&Value>, id: Uuid) -> WriteFailure {
    let Some(backend) = value.and_then(|failure| failure.pointer("/backend/_0")) else {
        return WriteFailure::Uncertain;
    };
    if let Some(command) = backend.pointer("/uncertain/command") {
        let receipt = command.as_str().and_then(|uuid| Uuid::parse_str(uuid).ok());
        return if receipt == Some(id) {
            WriteFailure::Uncertain
        } else {
            WriteFailure::InvalidReceipt
        };
    }
    let viewer = backend.pointer("/viewer/_0").unwrap_or(&Value::Null);
    let github = viewer.pointer("/gitHub/_0").unwrap_or(&Value::Null);
    let (message, stale_diff) = if viewer.get("diffRevisionChanged").is_some()
        || viewer.pointer("/reviewRejected/_0/staleRevision").is_some()
    {
        (
            "The base or head commit changed on GitHub. Review the current diff.",
            true,
        )
    } else if let Some(graphql) = viewer.get("fileViewedGraphQL") {
        let message = match (graphql["stage"].as_str(), graphql["reason"].as_str()) {
            (_, Some("accessDenied")) => {
                "GitHub denied access while changing Viewed. Check your GitHub session and repository permissions."
            }
            (_, Some("targetUnavailable")) => {
                "GitHub could not find this pull request or file. Check your repository access and refresh the pull request."
            }
            (Some("preflight"), _) => {
                "GitHub could not verify the current diff. Refresh the pull request before changing Viewed."
            }
            (Some("mutation"), _) => {
                "GitHub rejected the Viewed change. Refresh the pull request and try again."
            }
            _ => return WriteFailure::Uncertain,
        };
        (message, false)
    } else if backend.get("signedOut").is_some()
        || github.get("missingSession").is_some()
        || github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(401)
    {
        ("Sign in to GitHub and reopen this pull request.", false)
    } else if backend.get("denied").is_some()
        || viewer.get("actionRejected").is_some()
        || github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(403)
    {
        (
            "GitHub denied this change. Check your permissions and refresh the pull request.",
            false,
        )
    } else if backend.get("expiredReference").is_some()
        || backend.get("staleReference").is_some()
        || backend.get("staleGeneration").is_some()
    {
        (
            "This pull request changed. Refresh it before trying again.",
            false,
        )
    } else if github.pointer("/httpStatus/_0").and_then(Value::as_u64) == Some(404) {
        (
            "GitHub could not find this pull request or file. Check your repository access and refresh the pull request.",
            false,
        )
    } else if github.get("transportUnavailable").is_some() {
        (
            "Could not reach GitHub. Check your connection and try again.",
            false,
        )
    } else if github.get("invalidResponse").is_some() {
        (
            "GitHub returned an unreadable response. Refresh the pull request and try again.",
            false,
        )
    } else if backend.get("throttled").is_some() || github.get("throttled").is_some() {
        (
            "GitHub is limiting requests. Wait before trying again.",
            false,
        )
    } else if viewer.get("reviewRejected").is_some()
        || viewer.get("gitHub").is_some()
        || backend.get("invalidMessage").is_some()
        || backend.get("capacityExceeded").is_some()
    {
        (
            "GitHub rejected the change. Refresh the pull request and try again.",
            false,
        )
    } else {
        return WriteFailure::Uncertain;
    };
    WriteFailure::Rejected {
        message: message.into(),
        stale_diff,
    }
}

#[cfg(test)]
mod viewer_write_tests {
    use super::*;

    #[test]
    fn viewed_failures_distinguish_http_and_graphql_outcomes() {
        let id = Uuid::new_v4();
        for (viewer, expected) in [
            (
                json!({"gitHub":{"_0":{"httpStatus":{"_0":401}}}}),
                "Sign in",
            ),
            (json!({"gitHub":{"_0":{"httpStatus":{"_0":403}}}}), "denied"),
            (
                json!({"gitHub":{"_0":{"transportUnavailable":{}}}}),
                "connection",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"preflight","reason":"accessDenied"}}),
                "permissions",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"preflight","reason":"rejected"}}),
                "verify the current diff",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"targetUnavailable"}}),
                "could not find",
            ),
            (
                json!({"fileViewedGraphQL":{"stage":"mutation","reason":"rejected"}}),
                "rejected the Viewed change",
            ),
        ] {
            let failure = json!({"backend":{"_0":{"viewer":{"_0":viewer}}}});
            assert!(matches!(
                write_failure(Some(&failure), id),
                WriteFailure::Rejected { message, stale_diff: false } if message.contains(expected)
            ));
        }
    }

    #[test]
    fn typed_uncertainty_is_fenced_to_the_original_command() {
        let id = Uuid::new_v4();
        let failure = json!({"backend":{"_0":{"uncertain":{"command":id}}}});
        assert!(matches!(
            write_failure(Some(&failure), id),
            WriteFailure::Uncertain
        ));
        assert!(matches!(
            write_failure(Some(&failure), Uuid::new_v4()),
            WriteFailure::InvalidReceipt
        ));
        assert!(matches!(write_failure(None, id), WriteFailure::Uncertain));
    }

    #[test]
    fn stale_diff_rejection_requests_revalidation_and_keeps_the_draft() {
        let id = Uuid::new_v4();
        for failure in [
            json!({"diffRevisionChanged":{}}),
            json!({"reviewRejected":{"_0":{"staleRevision":{}}}}),
        ] {
            let response = json!({"backend":{"_0":{"viewer":{"_0":failure}}}});
            assert!(matches!(
                write_failure(Some(&response), id),
                WriteFailure::Rejected {
                    stale_diff: true,
                    ..
                }
            ));
        }
        let denied = json!({"backend":{"_0":{"denied":{}}}});
        assert!(matches!(
            write_failure(Some(&denied), id),
            WriteFailure::Rejected {
                stale_diff: false,
                ..
            }
        ));
    }
}
