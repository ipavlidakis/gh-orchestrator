//! Review drafts and receipts belong to one viewer window and signed scope.

use super::wire::{Activity, Comment, Revision, Thread};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const ANNOTATION_LIMIT: usize = 100;
const FOUNDATION_EPOCH: f64 = 978_307_200.;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub(super) enum Side {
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
pub(super) struct Selection {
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
pub(super) enum Event {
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
pub(super) struct Annotation {
    pub selection: Selection,
    pub body: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct FormalDraft {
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
pub(super) struct Submission {
    pub revision: Revision,
    event: Event,
    body: String,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Reply(String),
    Line {
        selection: Selection,
        revision: Revision,
    },
    Review,
    Resolution(String),
}

#[derive(Clone, Debug)]
pub(super) enum Action {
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
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Evidence {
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
pub(super) struct Attempt {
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
            Action::Reply { evidence, .. } | Action::Line { evidence, .. } => {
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
pub(super) struct Resolution {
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

pub(crate) enum WriteFailure {
    Uncertain,
    InvalidReceipt,
    Rejected { message: String, stale_diff: bool },
}

pub(super) enum Confirmed {
    Comment(Comment),
    Review(Activity),
    Resolution(Resolution),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Sending,
    Uncertain,
    Checking,
}

#[derive(Default)]
pub(super) struct Writes {
    replies: HashMap<String, String>,
    lines: HashMap<Selection, String>,
    pub formal: FormalDraft,
    pub composer: Option<Target>,
    pub composer_epoch: u64,
    pending: Option<(Attempt, Phase)>,
    pub message: Option<String>,
    pub posted_url: Option<String>,
}

impl Writes {
    pub fn phase(&self) -> Option<Phase> {
        self.pending.as_ref().map(|(_, phase)| *phase)
    }

    pub fn pending_target(&self) -> Option<Target> {
        self.pending.as_ref().map(|(attempt, _)| attempt.target())
    }

    pub fn matches(&self, id: Uuid, phase: Phase) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(attempt, active)| attempt.id == id && *active == phase)
    }

    pub fn open(&mut self, target: Target) {
        if self.pending_target().is_some_and(|active| active != target) {
            return;
        }
        if self.composer.as_ref() != Some(&target) && self.pending.is_none() {
            self.message = None;
        }
        if self.composer.as_ref() != Some(&target) {
            self.composer_epoch += 1;
        }
        self.composer = Some(target);
    }

    pub fn dismiss(&mut self) {
        self.composer = None;
    }

    pub fn body(&self, target: &Target) -> &str {
        match target {
            Target::Reply(thread) => self.replies.get(thread).map_or("", String::as_str),
            Target::Line { selection, .. } => self.lines.get(selection).map_or("", String::as_str),
            Target::Review => &self.formal.body,
            Target::Resolution(_) => "",
        }
    }

    pub fn edit_body(&mut self, body: String) {
        if self.pending.is_some() {
            return;
        }
        match self.composer.as_ref() {
            Some(Target::Reply(thread)) => {
                self.replies.insert(thread.clone(), body);
            }
            Some(Target::Line { selection, .. }) => {
                self.lines.insert(selection.clone(), body);
            }
            Some(Target::Review) => self.formal.body = body,
            _ => {}
        }
    }

    pub fn can_annotate(&self, selection: &Selection, revision: &Revision) -> bool {
        self.pending.is_none()
            && self
                .formal
                .revision
                .as_ref()
                .is_none_or(|current| current == revision)
            && (self.formal.annotations.len() < ANNOTATION_LIMIT
                || self
                    .formal
                    .annotations
                    .iter()
                    .any(|annotation| &annotation.selection == selection))
    }

    pub fn add_annotation(&mut self) {
        let Some(Target::Line {
            selection,
            revision,
        }) = self.composer.clone()
        else {
            return;
        };
        if !self.can_annotate(&selection, &revision) {
            return;
        }
        let Some(body) = self
            .lines
            .remove(&selection)
            .filter(|body| !body.trim().is_empty())
        else {
            return;
        };
        self.formal.revision = Some(revision);
        if let Some(annotation) = self
            .formal
            .annotations
            .iter_mut()
            .find(|annotation| annotation.selection == selection)
        {
            annotation.body = body;
        } else {
            self.formal.annotations.push(Annotation { selection, body });
        }
        self.composer = None;
    }

    pub fn draft_action(&self, known_ids: BTreeSet<String>) -> Option<Action> {
        let target = self.composer.as_ref()?;
        let body = self.body(target);
        Some(match target {
            Target::Reply(thread) if !body.trim().is_empty() => Action::Reply {
                thread: thread.clone(),
                evidence: Evidence::new(body.to_owned(), known_ids),
            },
            Target::Line {
                selection,
                revision,
            } if selection.valid() && !body.trim().is_empty() => Action::Line {
                selection: selection.clone(),
                revision: revision.clone(),
                evidence: Evidence::new(body.to_owned(), known_ids),
            },
            Target::Review => Action::Review(self.formal.submission()?),
            _ => return None,
        })
    }

    pub fn begin(&mut self, action: Action) -> Option<Attempt> {
        if self.pending.is_some() {
            return None;
        }
        let attempt = Attempt {
            id: Uuid::new_v4(),
            action,
        };
        self.pending = Some((attempt.clone(), Phase::Sending));
        self.message = None;
        self.posted_url = None;
        Some(attempt)
    }

    pub fn check(&mut self) -> Option<Attempt> {
        let (attempt, phase) = self.pending.as_mut()?;
        if *phase != Phase::Uncertain {
            return None;
        }
        *phase = Phase::Checking;
        Some(attempt.clone())
    }

    pub fn uncertain(&mut self, id: Uuid) {
        if let Some((attempt, phase)) = self
            .pending
            .as_mut()
            .filter(|(attempt, _)| attempt.id == id)
        {
            *phase = Phase::Uncertain;
            self.message = Some(
                match attempt.action {
                    Action::Resolve { .. } => "GitHub has yet to confirm this thread change.",
                    Action::Review(_) => {
                        "GitHub may have received this review. Your draft is still here."
                    }
                    _ => "GitHub may have posted this comment. Your draft is still here.",
                }
                .into(),
            );
        }
    }

    pub fn reject(&mut self, id: Uuid, message: String) {
        if self.matches(id, Phase::Sending) {
            self.pending = None;
            self.message = Some(message);
        }
    }

    pub fn complete(&mut self, id: Uuid, outcome: &Confirmed) {
        let Some((attempt, _)) = self.pending.take_if(|(attempt, _)| attempt.id == id) else {
            return;
        };
        let target = attempt.target();
        match &target {
            Target::Reply(thread) => {
                self.replies.remove(thread);
            }
            Target::Line { selection, .. } => {
                self.lines.remove(selection);
            }
            Target::Review => self.formal = FormalDraft::default(),
            Target::Resolution(_) => {}
        }
        if self.composer.as_ref() == Some(&target) {
            self.composer = None;
        }
        (self.message, self.posted_url) = match outcome {
            Confirmed::Comment(comment) => {
                (Some("Comment posted.".into()), Some(comment.url.clone()))
            }
            Confirmed::Review(review) => (Some("Review submitted.".into()), review.url.clone()),
            Confirmed::Resolution(_) => (None, None),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn revision() -> Revision {
        Revision {
            id: "PR_fixture".into(),
            base_ref_oid: "base".into(),
            head_ref_oid: "head".into(),
        }
    }

    fn selection(start_side: Side, end_side: Side, start: u32, end: u32) -> Selection {
        Selection {
            path: "Sources/Branches.swift".into(),
            start,
            end,
            start_side,
            end_side,
        }
    }

    #[test]
    fn lost_reply_uses_original_evidence_and_never_issues_another_write() {
        let mut writes = Writes::default();
        let target = Target::Reply("thread-3".into());
        writes.open(target.clone());
        writes.edit_body("Fixture reply".into());
        writes.dismiss();
        writes.open(target.clone());
        let draft = writes.draft_action(["previous".into()].into()).unwrap();
        let attempt = writes.begin(draft.clone()).unwrap();
        assert_eq!(
            attempt.operation().1,
            json!({"threadID":"thread-3","body":"Fixture reply"})
        );
        assert!(writes.begin(draft.clone()).is_none());
        writes.uncertain(Uuid::new_v4());
        assert_eq!(writes.phase(), Some(Phase::Sending));
        writes.uncertain(attempt.id);
        assert!(writes.begin(draft).is_none());
        writes.edit_body("Late keyboard input".into());
        assert_eq!(writes.body(&target), "Fixture reply");
        let check = writes.check().unwrap();
        assert_eq!(check.id, attempt.id);
        let (operation, fields, reply) = check.confirmation().unwrap();
        assert_eq!((operation, reply), ("confirmComment", "confirmedComment"));
        assert_eq!(fields["confirmation"]["knownIDs"], json!(["previous"]));
        assert_eq!(fields["confirmation"]["body"], "Fixture reply");
        assert!(writes.check().is_none());
        let mut value = json!({"id":"previous","body":"Fixture reply","url":"https://github.com/octo-labs/workbench/pull/42#discussion_r42","createdAt":819_999_000.0});
        assert!(check.outcome(value.clone()).is_none());
        value["id"] = json!("confirmed");
        writes.complete(attempt.id, &check.outcome(value).unwrap());
        assert!(writes.body(&target).is_empty());
        assert!(writes.composer.is_none());
    }

    #[test]
    fn old_new_and_cross_side_coordinates_keep_the_original_revision_and_draft() {
        for (start, end, first, last) in [
            (Side::Left, Side::Left, 3, 3),
            (Side::Right, Side::Right, 4, 6),
            (Side::Left, Side::Right, 12, 4),
        ] {
            let selection = selection(start, end, first, last);
            let revision = revision();
            let target = Target::Line {
                selection: selection.clone(),
                revision: revision.clone(),
            };
            let mut writes = Writes::default();
            writes.open(target.clone());
            writes.edit_body("Keep this Markdown\n".into());
            let action = writes.draft_action(BTreeSet::new()).unwrap();
            let attempt = writes.begin(action).unwrap();
            let (operation, fields, _) = attempt.operation();
            assert_eq!(operation, "addLineComment");
            assert_eq!(fields["expected"], json!(revision));
            assert_eq!(fields["selection"], json!(selection));
            writes.reject(attempt.id, "The revision changed".into());
            assert_eq!(writes.body(&target), "Keep this Markdown\n");
            let replacement = Revision {
                head_ref_oid: "new head".into(),
                ..revision
            };
            writes.open(Target::Line {
                selection,
                revision: replacement,
            });
            assert_eq!(
                writes.body(writes.composer.as_ref().unwrap()),
                "Keep this Markdown\n"
            );
        }
    }

    #[test]
    fn review_outcomes_enforce_required_content_and_pin_the_receipt_uuid() {
        let mut writes = Writes::default();
        let revision = revision();
        let selection = selection(Side::Right, Side::Right, 2, 4);
        writes.open(Target::Line {
            selection,
            revision: revision.clone(),
        });
        writes.edit_body("Line annotation".into());
        writes.add_annotation();
        writes.open(Target::Review);
        for (event, text, label, state) in [
            (Event::Comment, "", "COMMENT", "COMMENTED"),
            (Event::Approve, "", "APPROVE", "APPROVED"),
            (
                Event::RequestChanges,
                "Please address the annotation.",
                "REQUEST_CHANGES",
                "CHANGES_REQUESTED",
            ),
        ] {
            writes.formal.event = event;
            writes.edit_body("   ".into());
            assert_eq!(
                writes.draft_action(BTreeSet::new()).is_none(),
                event == Event::RequestChanges
            );
            writes.edit_body(text.into());
            let action = writes.draft_action(BTreeSet::new()).unwrap();
            let attempt = Attempt {
                id: Uuid::new_v4(),
                action,
            };
            let (_, fields, _) = attempt.operation();
            assert_eq!(fields["_0"]["event"], label);
            assert_eq!(fields["_0"]["revision"], json!(revision));
            assert_eq!(fields["_0"]["annotations"][0]["body"], "Line annotation");
            assert_eq!(
                attempt.confirmation().unwrap().1,
                json!({"attempt":attempt.id})
            );
            let mut response = json!({"kind":"PullRequestReview","id":"fixture-review","state":"PENDING","body":text,"createdAt":819_999_000.0});
            assert!(attempt.outcome(response.clone()).is_none());
            response["state"] = json!(state);
            assert!(matches!(
                attempt.outcome(response),
                Some(Confirmed::Review(_))
            ));
        }
    }

    #[test]
    fn resolution_receipt_requires_the_original_thread_and_requested_state() {
        for resolved in [false, true] {
            let attempt = Attempt {
                id: Uuid::new_v4(),
                action: Action::Resolve {
                    thread: "thread-3".into(),
                    resolved,
                },
            };
            assert_eq!(
                attempt.operation().1,
                json!({"threadID":"thread-3","resolved":resolved})
            );
            assert!(attempt.confirmation().is_none());
            assert!(
                attempt
                    .outcome(json!({"id":"another-thread","isResolved":resolved}))
                    .is_none()
            );
            assert!(
                attempt
                    .outcome(json!({"id":"thread-3","isResolved":!resolved}))
                    .is_none()
            );
            assert!(matches!(
                attempt.outcome(json!({"id":"thread-3","isResolved":resolved})),
                Some(Confirmed::Resolution(_))
            ));
        }
    }
}
