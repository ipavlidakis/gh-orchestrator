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
    replies: HashMap<String, String>,
    lines: HashMap<Selection, String>,
    files: HashMap<String, String>,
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
            Target::File { path, .. } => self.files.get(path).map_or("", String::as_str),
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
            Some(Target::File { path, .. }) => {
                self.files.insert(path.clone(), body);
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

    pub fn add_annotation(&mut self) -> bool {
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
            Target::File { path, revision } if !body.trim().is_empty() => Action::File {
                path: path.clone(),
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
            Target::File { path, .. } => {
                self.files.remove(path);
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
