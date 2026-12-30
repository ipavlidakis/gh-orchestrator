//! Review drafts and receipts belong to one viewer window and signed scope.
pub use gh_backend::viewer::WriteFailure;
use std::time::{SystemTime, UNIX_EPOCH};

use super::wire::{Activity, Comment, LifecycleStatus, Revision, Thread};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

const ANNOTATION_LIMIT: usize = 100;
const FOUNDATION_EPOCH: f64 = 978_307_200.;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Old",
            Self::Right => "New",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub path: String,
    pub start: u32,
    pub end: u32,
    pub start_side: Side,
    pub end_side: Side,
}

impl Selection {
    pub fn valid(&self) -> bool {
        !self.path.is_empty()
            && self.start > 0
            && self.end > 0
            && (self.start_side != self.end_side || self.start <= self.end)
    }

    pub fn label(&self) -> String {
        let side = self.start_side.label();
        match (self.start == self.end, self.start_side == self.end_side) {
            (true, true) => format!("{side} line {}", self.start),
            (false, true) => format!("{side} lines {}–{}", self.start, self.end),
            (_, false) => format!(
                "{side} line {} – {} line {}",
                self.start,
                self.end_side.label(),
                self.end
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Event {
    #[default]
    Comment,
    Approve,
    RequestChanges,
}

impl Event {
    fn submitted_state(self) -> &'static str {
        match self {
            Self::Comment => "COMMENTED",
            Self::Approve => "APPROVED",
            Self::RequestChanges => "CHANGES_REQUESTED",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Annotation {
    #[serde(skip)]
    pub id: Uuid,
    pub selection: Selection,
    pub body: String,
    /// The diff rows the comment was written against, for the review panel.
    #[serde(skip)]
    pub context: Vec<DiffRow>,
}

#[derive(Clone, Debug, Default)]
pub struct FormalDraft {
    pub revision: Option<Revision>,
    pub event: Event,
    pub body: String,
    pub annotations: Vec<Annotation>,
}

impl FormalDraft {
    pub fn is_empty(&self) -> bool {
        self.body.trim().is_empty() && self.annotations.is_empty()
    }

    fn submission(&self) -> Option<Submission> {
        let revision = self.revision.clone()?;
        let has_body = !self.body.trim().is_empty();
        let valid = match self.event {
            Event::Comment => has_body || !self.annotations.is_empty(),
            Event::Approve => true,
            Event::RequestChanges => has_body,
        } && self
            .annotations
            .iter()
            .all(|annotation| !annotation.body.trim().is_empty());
        valid.then(|| Submission {
            revision,
            event: self.event,
            body: self.body.clone(),
            annotations: self.annotations.clone(),
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Submission {
    pub revision: Revision,
    event: Event,
    body: String,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new comment on the pull request.
    Comment,
    /// The reactions of a comment.
    Reaction(String),
    Reply(String),
    Line {
        selection: Selection,
        revision: Revision,
    },
    Review,
    Resolution(String),
    Deletion(String),
    Lifecycle(LifecycleChange),
    Merge(MergeRequest),
    Task(String),
    Metadata(Field),
}

#[derive(Clone, Debug)]
pub enum Action {
    Comment {
        pull_request: String,
        evidence: Evidence,
    },
    /// Adds or removes the person's reaction on a comment.
    React(Reaction),
    Reply {
        thread: String,
        evidence: Evidence,
    },
    Line {
        selection: Selection,
        revision: Revision,
        evidence: Evidence,
    },
    Review(Submission),
    Resolve {
        thread: String,
        resolved: bool,
    },
    Delete(Deletion),
    Lifecycle {
        change: LifecycleChange,
        expected: LifecycleStatus,
    },
    Merge(MergeRequest),
    Task(TaskEdit),
    Metadata(MetadataEdit),
}

/// One comment the viewer wrote. `thread` is absent for a top-level comment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deletion {
    pub comment: String,
    pub thread: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    body: String,
    started: f64,
    #[serde(rename = "knownIDs")]
    known_ids: BTreeSet<String>,
}

impl Evidence {
    fn new(body: String, known_ids: BTreeSet<String>) -> Self {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        Self {
            body,
            started: unix - FOUNDATION_EPOCH,
            known_ids,
        }
    }
}

impl Action {
    pub(crate) fn comment(pull_request: String, body: String, known: BTreeSet<String>) -> Self {
        Self::Comment {
            pull_request,
            evidence: Evidence::new(body, known),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Attempt {
    pub id: Uuid,
    pub action: Action,
}

impl Attempt {
    pub fn target(&self) -> Target {
        match &self.action {
            Action::Comment { .. } => Target::Comment,
            Action::React(reaction) => Target::Reaction(reaction.subject.clone()),
            Action::Reply { thread, .. } => Target::Reply(thread.clone()),
            Action::Line {
                selection,
                revision,
                ..
            } => Target::Line {
                selection: selection.clone(),
                revision: revision.clone(),
            },
            Action::Review(_) => Target::Review,
            Action::Resolve { thread, .. } => Target::Resolution(thread.clone()),
            Action::Delete(deletion) => Target::Deletion(deletion.comment.clone()),
            Action::Lifecycle { change, .. } => Target::Lifecycle(*change),
            Action::Merge(request) => Target::Merge(request.clone()),
            Action::Task(edit) => Target::Task(edit.row().to_owned()),
            Action::Metadata(edit) => Target::Metadata(edit.field()),
        }
    }

    pub fn operation(&self) -> (&'static str, Value, &'static str) {
        match &self.action {
            Action::Comment {
                pull_request,
                evidence,
            } => (
                "addComment",
                json!({"pullRequestID":pull_request,"body":evidence.body}),
                "comment",
            ),
            Action::React(reaction) => reaction.operation(),
            Action::Reply { thread, evidence } => (
                "reply",
                json!({"threadID":thread,"body":evidence.body}),
                "comment",
            ),
            Action::Line {
                selection,
                revision,
                evidence,
            } => (
                "addLineComment",
                json!({"selection":selection,"body":evidence.body,"expected":revision}),
                "comment",
            ),
            Action::Review(submission) => ("submitReview", json!({"_0":submission}), "review"),
            Action::Resolve { thread, resolved } => (
                "setResolved",
                json!({"threadID":thread,"resolved":resolved}),
                "resolution",
            ),
            Action::Delete(deletion) => (
                "deleteComment",
                json!({"commentID":deletion.comment}),
                "acknowledged",
            ),
            Action::Lifecycle { change, expected } => (
                "updateLifecycle",
                json!({"action":change,"expected":expected}),
                "lifecycle",
            ),
            Action::Merge(request) => ("merge", json!({"_0":request}), "merge"),
            Action::Task(edit) => match &edit.comment {
                None => (
                    "setDescriptionTask",
                    json!({"offset":edit.task.offset,"checked":!edit.task.checked,
                        "expectedBody":edit.body}),
                    "description",
                ),
                Some(comment) => (
                    "updateComment",
                    json!({"_0":comment,"body":edit.updated(),
                        "expected":{"body":edit.body,"lastEditedAt":edit.last_edited_at}}),
                    "comment",
                ),
            },
            Action::Metadata(edit) => edit.operation(),
        }
    }

    pub fn confirmation(&self) -> Option<(&'static str, Value, &'static str)> {
        Some(match &self.action {
            // No thread means a comment on the pull request itself.
            Action::Comment { evidence, .. } => (
                "confirmComment",
                json!({"threadID":null,"confirmation":evidence}),
                "confirmedComment",
            ),
            Action::Reply { thread, evidence } => (
                "confirmComment",
                json!({"threadID":thread,"confirmation":evidence}),
                "confirmedComment",
            ),
            Action::Line {
                selection,
                evidence,
                ..
            } => (
                "confirmLineComment",
                json!({"selection":selection,"confirmation":evidence}),
                "confirmedComment",
            ),
            Action::Review(_) => (
                "confirmReview",
                json!({"attempt":self.id}),
                "confirmedReview",
            ),
            Action::Lifecycle { .. } => ("lifecycleStatus", json!({}), "lifecycleStatus"),
            Action::Merge(_) => ("summary", json!({}), "summary"),
            Action::Task(edit) => match &edit.comment {
                None => ("summary", json!({}), "summary"),
                Some(comment) => ("comment", json!({"_0":comment}), "comment"),
            },
            Action::Metadata(edit) => edit.confirmation(),
            Action::Resolve { .. } | Action::Delete(_) | Action::React(_) => return None,
        })
    }

    pub fn outcome(&self, value: Value) -> Option<Confirmed> {
        match &self.action {
            Action::Comment { evidence, .. }
            | Action::Reply { evidence, .. }
            | Action::Line { evidence, .. } => {
                let comment: Comment = serde_json::from_value(value).ok()?;
                (!comment.id.is_empty() && !evidence.known_ids.contains(&comment.id))
                    .then_some(Confirmed::Comment(comment))
            }
            Action::React(reaction) => reaction.outcome(value).map(Confirmed::Reaction),
            Action::Review(submission) => {
                let review: Activity = serde_json::from_value(value).ok()?;
                (!review.id.is_empty()
                    && review.kind == "PullRequestReview"
                    && review.state.as_deref() == Some(submission.event.submitted_state()))
                .then_some(Confirmed::Review(review))
            }
            Action::Resolve { thread, resolved } => {
                let actual: Resolution = serde_json::from_value(value).ok()?;
                (&actual.id == thread && actual.is_resolved == *resolved)
                    .then_some(Confirmed::Resolution(actual))
            }
            Action::Delete(_) => value.is_null().then_some(Confirmed::Deleted),
            Action::Lifecycle { change, expected } => {
                let actual: LifecycleStatus = serde_json::from_value(value).ok()?;
                (actual.id == expected.id && change.applied(&actual))
                    .then_some(Confirmed::Lifecycle(actual))
            }
            Action::Merge(request) => {
                let update: MergeUpdate = serde_json::from_value(value).ok()?;
                request.applied(&update).then_some(Confirmed::Merge(update))
            }
            Action::Task(edit) => {
                let text: EditedText = serde_json::from_value(value).ok()?;
                edit.applied(&text.body).then_some(Confirmed::Task(text))
            }
            Action::Metadata(edit) => edit.outcome(value).map(Confirmed::Metadata),
        }
    }

    /// The confirmed result, if a read taken after a lost response shows it.
    pub fn observed(&self, value: Value) -> Option<Confirmed> {
        match &self.action {
            Action::Metadata(edit) => edit.observed(value).map(Confirmed::Metadata),
            _ => self.outcome(value),
        }
    }

    /// Whether a read taken after a lost response shows the write had no effect.
    /// GitHub can still finish a merge after such a read, so a merge stays uncertain.
    pub fn left_unchanged(&self, value: &Value) -> bool {
        match &self.action {
            Action::Lifecycle { change, expected } => LifecycleStatus::deserialize(value)
                .is_ok_and(|actual| actual.id == expected.id && !change.applied(&actual)),
            Action::Task(edit) => value["body"] == edit.body.as_str(),
            Action::Metadata(edit) => edit.left_unchanged(value),
            _ => false,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolution {
    pub id: String,
    pub is_resolved: bool,
    pub viewer_can_resolve: Option<bool>,
    pub viewer_can_unresolve: Option<bool>,
}

impl Resolution {
    pub fn from_thread(thread: &Thread) -> Self {
        Self {
            id: thread.id.clone(),
            is_resolved: thread.is_resolved,
            viewer_can_resolve: thread.viewer_can_resolve,
            viewer_can_unresolve: thread.viewer_can_unresolve,
        }
    }
}

/// The text GitHub stored after a task change.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditedText {
    pub body: String,
    #[serde(rename = "bodyHTML")]
    pub body_html: Option<String>,
    pub last_edited_at: Option<f64>,
}

pub enum Confirmed {
    Comment(Comment),
    Reaction(Reactions),
    Review(Activity),
    Resolution(Resolution),
    Deleted,
    Lifecycle(LifecycleStatus),
    Merge(MergeUpdate),
    Task(EditedText),
    Metadata(MetadataReceipt),
}

impl Confirmed {
    /// Whether the dashboard shows the value that this write changed.
    pub fn changes_dashboard(&self) -> bool {
        match self {
            Self::Lifecycle(_) | Self::Merge(_) => true,
            Self::Metadata(receipt) => !matches!(receipt, MetadataReceipt::Project(_)),
            _ => false,
        }
    }
}

mod context;
#[cfg(feature = "render-fixture")]
mod every_write;
mod lifecycle;
mod merge;
mod metadata;
mod reaction;
mod tasks;
mod writes;
pub use context::DiffRow;
#[cfg(feature = "render-fixture")]
pub use every_write::one_of_each_write;
pub use lifecycle::LifecycleChange;
pub use merge::{MergeAction, MergeMethod, MergeRequest, MergeUpdate};
pub use metadata::{Edit, Field, MetadataEdit, MetadataReceipt};
pub(crate) use reaction::reacted;
pub use reaction::{Content, Reaction, Reactions};
pub use tasks::{Task, TaskEdit, tasks};
pub use writes::{Phase, Writes};

#[cfg(test)]
mod tests;
