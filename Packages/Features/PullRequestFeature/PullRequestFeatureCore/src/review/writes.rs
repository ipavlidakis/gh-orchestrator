use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Sending,
    Uncertain,
    Checking,
}

#[derive(Default)]
pub struct Writes {
    comment: String,
    replies: HashMap<String, String>,
    lines: HashMap<Selection, String>,
    pub formal: FormalDraft,
    pub composer: Option<Target>,
    pub composer_epoch: u64,
    pending: Option<(Attempt, Phase)>,
    pub message: Option<String>,
    /// Whether `message` reports a change GitHub did not make.
    pub failed: bool,
    pub posted_url: Option<String>,
}

impl Writes {
    /// Whether closing the window would lose text that the person wrote.
    pub fn unsent(&self) -> bool {
        !self.drafts().is_empty()
    }

    /// Every text that the person wrote and GitHub did not confirm.
    pub fn drafts(&self) -> Vec<&str> {
        let notes = self
            .formal
            .annotations
            .iter()
            .map(|note| note.body.as_str());
        std::iter::once(self.comment.as_str())
            .chain(sorted(self.replies.values()))
            .chain(sorted(self.lines.values()))
            .chain(std::iter::once(self.formal.body.as_str()))
            .chain(notes)
            .filter(|text| !text.trim().is_empty())
            .collect()
    }

    pub fn phase(&self) -> Option<Phase> {
        self.pending.as_ref().map(|(_, phase)| *phase)
    }

    pub fn pending_target(&self) -> Option<Target> {
        self.pending.as_ref().map(|(attempt, _)| attempt.target())
    }

    /// The task change that GitHub has not settled.
    pub(crate) fn pending_task(&self) -> Option<&TaskEdit> {
        match &self.pending.as_ref()?.0.action {
            Action::Task(edit) => Some(edit),
            _ => None,
        }
    }

    /// The metadata edit that GitHub has not settled.
    pub fn pending_metadata(&self) -> Option<(&MetadataEdit, Phase)> {
        match &self.pending {
            Some((attempt, phase)) => match &attempt.action {
                Action::Metadata(edit) => Some((edit, *phase)),
                _ => None,
            },
            None => None,
        }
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
            self.failed = false;
        }
        if self.composer.as_ref() != Some(&target) {
            self.composer_epoch += 1;
        }
        // Commenting on the same lines again edits the pending comment there.
        if let Target::Line { selection, .. } = &target
            && let Some(pending) = self
                .formal
                .annotations
                .iter()
                .find(|annotation| &annotation.selection == selection)
        {
            self.lines
                .entry(selection.clone())
                .or_insert_with(|| pending.body.clone());
        }
        self.composer = Some(target);
    }

    pub fn dismiss(&mut self) {
        self.composer = None;
    }

    pub fn body(&self, target: &Target) -> &str {
        match target {
            Target::Comment => &self.comment,
            Target::Reply(thread) => self.replies.get(thread).map_or("", String::as_str),
            Target::Line { selection, .. } => self.lines.get(selection).map_or("", String::as_str),
            Target::Review => &self.formal.body,
            Target::Reaction(_)
            | Target::Resolution(_)
            | Target::Deletion(_)
            | Target::Lifecycle(_)
            | Target::Merge(_)
            | Target::Task(_)
            | Target::Metadata(_) => "",
        }
    }

    pub fn edit_body(&mut self, body: String) {
        if self.pending.is_some() {
            return;
        }
        match self.composer.as_ref() {
            Some(Target::Comment) => self.comment = body,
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

    pub fn add_annotation(&mut self, context: Vec<DiffRow>) -> bool {
        let Some(Target::Line {
            selection,
            revision,
        }) = self.composer.clone()
        else {
            return false;
        };
        if !self.can_annotate(&selection, &revision) {
            return false;
        }
        let Some(body) = self
            .lines
            .remove(&selection)
            .filter(|body| !body.trim().is_empty())
        else {
            return false;
        };
        self.formal.revision = Some(revision);
        let replacement = Annotation {
            id: Uuid::new_v4(),
            selection,
            body,
            context,
        };
        if let Some(annotation) = self
            .formal
            .annotations
            .iter_mut()
            .find(|annotation| annotation.selection == replacement.selection)
        {
            *annotation = replacement;
        } else {
            self.formal.annotations.push(replacement);
        }
        self.composer = None;
        true
    }

    pub fn draft_action(&self, known_ids: BTreeSet<String>) -> Option<Action> {
        let target = self.composer.as_ref()?;
        let body = self.body(target);
        Some(match target {
            // Needs the pull request, which the state has.
            Target::Comment => return None,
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
            Target::Merge(request) => Action::Merge(request.clone()),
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
        self.failed = false;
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

    /// Treats a change on its way as one without an answer.
    pub fn stop_waiting(&mut self) {
        let waiting = self
            .pending
            .as_ref()
            .filter(|(_, phase)| *phase != Phase::Uncertain);
        if let Some(id) = waiting.map(|(attempt, _)| attempt.id) {
            self.uncertain(id);
        }
    }

    pub fn uncertain(&mut self, id: Uuid) {
        // No read settles one reaction, and to add or remove it again is harmless. So it
        // does not stay pending and does not hold other changes back.
        if self.pending.as_ref().is_some_and(|(attempt, _)| {
            attempt.id == id && matches!(attempt.action, Action::React(_))
        }) {
            self.settle_failure("GitHub did not confirm the reaction.".into());
            return;
        }
        if let Some((attempt, phase)) = self
            .pending
            .as_mut()
            .filter(|(attempt, _)| attempt.id == id)
        {
            *phase = Phase::Uncertain;
            self.message = Some(unconfirmed(&attempt.action).into());
        }
    }

    /// What to say about a change that GitHub has not settled, if it is not a
    /// comment or a review that the viewer wrote.
    pub fn unconfirmed_change(&self) -> Option<&'static str> {
        let (attempt, _) = self.pending.as_ref()?;
        let written = matches!(
            attempt.target(),
            Target::Comment | Target::Reply(_) | Target::Line { .. } | Target::Review
        );
        (!written).then(|| unconfirmed(&attempt.action))
    }

    pub fn reject(&mut self, id: Uuid, message: String) {
        if self.matches(id, Phase::Sending) {
            self.settle_failure(message);
        }
    }

    /// Settles a lost response after a read showed that nothing changed.
    pub fn unchanged(&mut self, id: Uuid) {
        if self.matches(id, Phase::Checking) {
            self.settle_failure("GitHub still shows the previous state. Try again.".into());
        }
    }

    fn settle_failure(&mut self, message: String) {
        let Some((attempt, _)) = self.pending.take() else {
            return;
        };
        let target = attempt.target();
        let (action, closes) = match &attempt.action {
            Action::Delete(_) => ("Couldn’t delete the comment. ".into(), true),
            Action::Lifecycle { change, .. } => (change.failure().to_owned(), true),
            Action::Merge(request) => (request.action.failure().to_owned(), true),
            Action::Task(_) => ("Couldn’t update the task. ".into(), true),
            Action::React(_) => (String::new(), true),
            Action::Metadata(edit) => (edit.field().failure(), true),
            _ => (String::new(), false),
        };
        if closes && self.composer.as_ref() == Some(&target) {
            self.composer = None;
        }
        self.message = Some(format!("{action}{message}"));
        self.failed = true;
    }

    /// Drops the unsent review. A review that GitHub may have received stays.
    pub fn discard_review(&mut self) -> bool {
        if self.pending.is_some() || self.composer != Some(Target::Review) {
            return false;
        }
        self.formal = FormalDraft::default();
        self.composer = None;
        self.message = None;
        self.failed = false;
        true
    }

    pub fn complete(&mut self, id: Uuid, outcome: &Confirmed) {
        let Some((attempt, _)) = self.pending.take_if(|(attempt, _)| attempt.id == id) else {
            return;
        };
        let target = attempt.target();
        match &target {
            Target::Comment => self.comment.clear(),
            Target::Reply(thread) => {
                self.replies.remove(thread);
            }
            Target::Line { selection, .. } => {
                self.lines.remove(selection);
            }
            Target::Review => self.formal = FormalDraft::default(),
            Target::Reaction(_)
            | Target::Resolution(_)
            | Target::Deletion(_)
            | Target::Lifecycle(_)
            | Target::Merge(_)
            | Target::Task(_)
            | Target::Metadata(_) => {}
        }
        if self.composer.as_ref() == Some(&target) {
            self.composer = None;
        }
        (self.message, self.posted_url) = match outcome {
            Confirmed::Comment(comment) => {
                (Some("Comment posted.".into()), Some(comment.url.clone()))
            }
            Confirmed::Review(review) => (Some("Review submitted.".into()), review.url.clone()),
            Confirmed::Resolution(_)
            | Confirmed::Reaction(_)
            | Confirmed::Deleted
            | Confirmed::Lifecycle(_)
            | Confirmed::Merge(_)
            | Confirmed::Task(_)
            | Confirmed::Metadata(_) => (None, None),
        };
    }
}

/// The texts of a map, which has no order of its own, so they do not move between looks.
fn sorted<'a>(texts: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    let mut texts: Vec<_> = texts.map(String::as_str).collect();
    texts.sort_unstable();
    texts
}

fn unconfirmed(action: &Action) -> &'static str {
    match action {
        Action::Resolve { .. } => "GitHub has yet to confirm this thread change.",
        Action::Delete(_) => "GitHub may have deleted this comment.",
        Action::React(_) => "GitHub has yet to confirm this reaction.",
        Action::Lifecycle { .. } | Action::Metadata(_) => {
            "GitHub has yet to confirm this pull request change."
        }
        Action::Merge(_) => {
            "GitHub has yet to confirm this merge change. It will not be sent again."
        }
        Action::Task(_) => "GitHub has yet to confirm this task change.",
        Action::Review(_) => "GitHub may have received this review. Your draft is still here.",
        _ => "GitHub may have posted this comment. Your draft is still here.",
    }
}
