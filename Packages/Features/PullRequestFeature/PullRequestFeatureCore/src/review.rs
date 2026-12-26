//! Review drafts and receipts belong to one viewer window and signed scope.
pub use gh_backend::viewer::WriteFailure;
use std::time::{SystemTime, UNIX_EPOCH};

use super::wire::{Activity, Comment, Revision, Thread};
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
}

#[derive(Clone, Debug, Default)]
pub struct FormalDraft {
    pub revision: Option<Revision>,
    pub event: Event,
    pub body: String,
    pub annotations: Vec<Annotation>,
}

impl FormalDraft {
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
    Reply(String),
    Line {
        selection: Selection,
        revision: Revision,
    },
    File {
        path: String,
        revision: Revision,
    },
    Review,
    Resolution(String),
}

#[derive(Clone, Debug)]
pub enum Action {
    Reply {
        thread: String,
        evidence: Evidence,
    },
    Line {
        selection: Selection,
        revision: Revision,
        evidence: Evidence,
    },
    File {
        path: String,
        revision: Revision,
        evidence: Evidence,
    },
    Review(Submission),
    Resolve {
        thread: String,
        resolved: bool,
    },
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

#[derive(Clone, Debug)]
pub struct Attempt {
    pub id: Uuid,
    pub action: Action,
}

impl Attempt {
    pub fn target(&self) -> Target {
        match &self.action {
            Action::Reply { thread, .. } => Target::Reply(thread.clone()),
            Action::Line {
                selection,
                revision,
                ..
            } => Target::Line {
                selection: selection.clone(),
                revision: revision.clone(),
            },
            Action::File { path, revision, .. } => Target::File {
                path: path.clone(),
                revision: revision.clone(),
            },
            Action::Review(_) => Target::Review,
            Action::Resolve { thread, .. } => Target::Resolution(thread.clone()),
        }
    }

    pub fn operation(&self) -> (&'static str, Value, &'static str) {
        match &self.action {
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
            Action::File {
                path,
                revision,
                evidence,
            } => (
                "addFileComment",
                json!({"path":path,"body":evidence.body,"expected":revision}),
                "comment",
            ),
            Action::Review(submission) => ("submitReview", json!({"_0":submission}), "review"),
            Action::Resolve { thread, resolved } => (
                "setResolved",
                json!({"threadID":thread,"resolved":resolved}),
                "resolution",
            ),
        }
    }

    pub fn confirmation(&self) -> Option<(&'static str, Value, &'static str)> {
        Some(match &self.action {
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
            Action::File { path, evidence, .. } => (
                "confirmFileComment",
                json!({"path":path,"confirmation":evidence}),
                "confirmedComment",
            ),
            Action::Review(_) => (
                "confirmReview",
                json!({"attempt":self.id}),
                "confirmedReview",
            ),
            Action::Resolve { .. } => return None,
        })
    }

    pub fn outcome(&self, value: Value) -> Option<Confirmed> {
        match &self.action {
            Action::Reply { evidence, .. }
            | Action::Line { evidence, .. }
            | Action::File { evidence, .. } => {
                let comment: Comment = serde_json::from_value(value).ok()?;
                (!comment.id.is_empty() && !evidence.known_ids.contains(&comment.id))
                    .then_some(Confirmed::Comment(comment))
            }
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

pub enum Confirmed {
    Comment(Comment),
    Review(Activity),
    Resolution(Resolution),
}

mod writes;
pub use writes::{Phase, Writes};

#[cfg(test)]
mod tests;
