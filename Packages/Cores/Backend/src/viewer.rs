pub mod metadata;
mod read_failure;
mod write_failure;
pub(crate) use read_failure::read_failure;
pub use write_failure::{WriteFailure, write_failure};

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

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub nodes: Vec<T>,
    pub page_info: PageInfo,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PageInfo {
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub login: String,
    pub url: Option<String>,
    // Web documents block remote images. The native host loads this one for them.
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: Option<String>,
    pub title: String,
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub created_at: Option<f64>,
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
    pub merge_state_status: Option<String>,
    pub is_merge_queue_enabled: Option<bool>,
    pub viewer_can_merge_as_admin: Option<bool>,
    pub viewer_can_enable_auto_merge: Option<bool>,
    pub viewer_can_disable_auto_merge: Option<bool>,
    pub auto_merge_request: Option<AutoMerge>,
    pub review_decision: Option<String>,
    pub review_requests: Option<Page<ReviewRequest>>,
    pub is_archived: Option<bool>,
    pub locked: Option<bool>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub viewer_can_close: Option<bool>,
    pub viewer_can_reopen: Option<bool>,
    pub participants: Option<Participants>,
    pub repository: Option<ReviewRepository>,
    pub viewer_can_assign: Option<bool>,
    pub viewer_can_label: Option<bool>,
    pub assignees: Option<Page<metadata::Person>>,
    pub labels: Option<Page<metadata::Label>>,
    pub milestone: Option<metadata::Milestone>,
    pub closing_issues_references: Option<Page<metadata::LinkedIssue>>,
    /// Timeline totals for the commit, base change and force push, and comment
    /// and review entries.
    pub timeline_commits: Option<metadata::TimelineCount>,
    pub timeline_ref_changes: Option<metadata::TimelineCount>,
    pub timeline_comments: Option<metadata::TimelineCount>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participants {
    pub total_count: usize,
    pub nodes: Vec<Actor>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequest {
    pub id: String,
    pub requested_reviewer: Option<RequestedReviewer>,
    pub as_code_owner: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestedReviewer {
    pub id: Option<String>,
    pub login: Option<String>,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    #[serde(rename = "__typename")]
    pub kind: Option<String>,
    /// Teams only, and only from the review request read or write.
    pub slug: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReviewRepository {
    pub viewer_permission: Option<String>,
    pub is_archived: Option<bool>,
    pub merge_commit_allowed: bool,
    pub squash_merge_allowed: bool,
    pub rebase_merge_allowed: bool,
    pub auto_merge_allowed: bool,
}

impl ReviewRepository {
    /// The allowed merge methods, with squash first.
    pub fn merge_methods(&self) -> Vec<MergeMethod> {
        [
            (MergeMethod::Squash, self.squash_merge_allowed),
            (MergeMethod::Merge, self.merge_commit_allowed),
            (MergeMethod::Rebase, self.rebase_merge_allowed),
        ]
        .into_iter()
        .filter_map(|(method, allowed)| allowed.then_some(method))
        .collect()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum MergeMethod {
    Merge,
    Squash,
    Rebase,
}

impl MergeMethod {
    pub fn title(self) -> &'static str {
        match self {
            Self::Merge => "Create a merge commit",
            Self::Squash => "Squash and merge",
            Self::Rebase => "Rebase and merge",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::Merge => "Add all commits to the base branch with a merge commit.",
            Self::Squash => "Combine all commits into one commit on the base branch.",
            Self::Rebase => "Rebase each commit and add it to the base branch.",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoMerge {
    pub merge_method: MergeMethod,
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
    pub viewer_did_author: Option<bool>,
    pub viewer_can_delete: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub last_edited_at: Option<f64>,
    /// Shown as GitHub reports them.
    pub reaction_groups: Option<Value>,
    pub viewer_can_react: Option<bool>,
    /// The branches of a base change, or the commit SHAs of a force push.
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Activity {
    /// Whether this entry belongs to "Base changes and force pushes".
    pub fn is_ref_change(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "BaseRefChangedEvent"
                | "AutomaticBaseChangeSucceededEvent"
                | "HeadRefForcePushedEvent"
                | "BaseRefForcePushedEvent"
        )
    }

    pub fn can_delete(&self) -> bool {
        self.kind == "IssueComment"
            && self.viewer_did_author == Some(true)
            && self.viewer_can_delete == Some(true)
    }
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
    pub author_association: Option<String>,
    pub viewer_did_author: Option<bool>,
    pub viewer_can_delete: Option<bool>,
    pub viewer_can_update: Option<bool>,
    pub last_edited_at: Option<f64>,
    pub reaction_groups: Option<Value>,
    pub viewer_can_react: Option<bool>,
}

impl Comment {
    pub fn can_delete(&self) -> bool {
        self.viewer_did_author == Some(true) && self.viewer_can_delete == Some(true)
    }
}

/// The pull request state one lifecycle write expects and reports.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LifecycleStatus {
    pub id: String,
    pub state: String,
    pub is_draft: bool,
    pub is_archived: Option<bool>,
    pub locked: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CommentKind {
    IssueComment,
    PullRequestReviewComment,
    /// The body of a review, which only a task box changes.
    PullRequestReview,
}

/// The comment one edit changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CommentTarget {
    pub id: String,
    #[serde(rename = "pullRequestID")]
    pub pull_request_id: String,
    pub kind: CommentKind,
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
    /// Absent for the patches of the pull request, empty for its commits, else a commit's
    /// object ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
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

/// One commit of the pull request. The message is its first line.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Commit {
    pub sha: String,
    pub message: String,
    pub parents: usize,
}

/// A file of one commit, with its patch.
#[derive(Clone, Debug, Deserialize)]
pub struct CommitFile {
    #[serde(flatten)]
    pub patch: Patch,
    pub status: String,
    pub additions: u32,
    pub deletions: u32,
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
