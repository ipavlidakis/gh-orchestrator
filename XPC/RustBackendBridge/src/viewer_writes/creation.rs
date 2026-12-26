use super::{Bridge, Callbacks, Command, Failed, Owner, Read, Stage, codec};
use crate::settings::Platform;
use gh_rust_github_core::viewer::{DiffRevision, ViewerReadError};
use gh_rust_github_core::viewer_writes::{
    CommentCreateFailure, CommentCreateOutcome, DiffCommentCommand, DiffCommentLocation,
    LineCommentFailure, ReviewConfirmation, ReviewConfirmationNext, ReviewFailure,
};
use std::collections::VecDeque;
use std::time::{Duration, SystemTime};

const LINE_ATTEMPT_LIMIT: usize = 32;

pub(super) struct LineAttempt {
    pub(super) location: DiffCommentLocation,
    body: String,
    pub(super) revision: DiffRevision,
}

impl LineAttempt {
    pub(super) fn new(command: &DiffCommentCommand) -> Self {
        Self {
            location: command.location.clone(),
            body: command.body.clone(),
            revision: command.expected.clone(),
        }
    }
}

/// The v2 line confirmation omits a revision. Keep physically started drafts
/// with the issuing binding so a later catalog load cannot replace that revision.
#[derive(Default)]
pub(crate) struct LineAttempts {
    recent: VecDeque<(LineAttempt, SystemTime)>,
    evicted_through: Option<SystemTime>,
}

impl LineAttempts {
    pub(super) fn record(&mut self, attempt: LineAttempt, started: SystemTime) {
        if self.recent.len() == LINE_ATTEMPT_LIMIT
            && let Some((_, evicted)) = self.recent.pop_front()
        {
            self.evicted_through = Some(
                self.evicted_through
                    .map_or(evicted, |previous| previous.max(evicted)),
            );
        }
        self.recent.push_back((attempt, started));
    }

    pub(super) fn revision(
        &self,
        location: &DiffCommentLocation,
        body: &str,
        started: SystemTime,
    ) -> Option<DiffRevision> {
        if self
            .evicted_through
            .is_some_and(|evicted| started <= evicted)
        {
            return None;
        }
        let mut revisions = self.recent.iter().filter_map(|(attempt, posted)| {
            // The bridge clock truncates to milliseconds.
            (started < *posted + Duration::from_millis(1)
                && &attempt.location == location
                && attempt.body == body)
                .then_some(&attempt.revision)
        });
        let original = revisions.next()?;
        revisions
            .all(|revision| revision == original)
            .then(|| original.clone())
    }
}

impl From<CommentCreateFailure> for Failed {
    fn from(error: CommentCreateFailure) -> Self {
        match error {
            CommentCreateFailure::Admission(error) => error.into(),
            CommentCreateFailure::Read(error) => Self::Read(error),
            CommentCreateFailure::TargetChanged => Self::Code(10),
            CommentCreateFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl From<LineCommentFailure> for Failed {
    fn from(error: LineCommentFailure) -> Self {
        match error {
            LineCommentFailure::Admission(error) => error.into(),
            LineCommentFailure::Read(error) => Self::Read(ViewerReadError::Read(error)),
            LineCommentFailure::Recent(error) => Self::Read(error),
            LineCommentFailure::GraphQlRejected => Self::Code(15),
            LineCommentFailure::BlankBody
            | LineCommentFailure::TargetChanged
            | LineCommentFailure::UnexpectedCompletion
            | LineCommentFailure::InvalidResponse => Self::Code(8),
        }
    }
}

impl From<ReviewFailure> for Failed {
    fn from(error: ReviewFailure) -> Self {
        match error {
            ReviewFailure::Admission(error) => error.into(),
            ReviewFailure::Read(error) => Self::Read(error),
            ReviewFailure::InvalidContent => Self::ReviewRejected(0),
            ReviewFailure::StaleRevision => Self::ReviewRejected(1),
            ReviewFailure::Closed => Self::ReviewRejected(2),
            ReviewFailure::Archived => Self::ReviewRejected(3),
            ReviewFailure::Locked => Self::ReviewRejected(4),
            ReviewFailure::OwnPullRequest => Self::ReviewRejected(5),
            ReviewFailure::UnexpectedCompletion => Self::Code(8),
        }
    }
}

impl Bridge {
    pub(super) fn finish_viewer_creation(
        &mut self,
        owner: Owner,
        command: &Command,
        outcome: CommentCreateOutcome,
    ) {
        match outcome {
            CommentCreateOutcome::Confirmed(comment) => {
                self.viewer_write_payload(owner, codec::comment(&comment), true)
            }
            CommentCreateOutcome::Rejected(error) => {
                self.viewer_write_failure(owner, command, Failed::Rejected(error), false)
            }
            CommentCreateOutcome::Uncertain { command_id } => {
                self.viewer_write_uncertain(owner, command_id)
            }
        }
    }

    /// Empty success is a completed explicit read without a qualifying match.
    pub(super) fn finish_optional_viewer<T>(
        &mut self,
        owner: Owner,
        command: &Command,
        platform: &Platform,
        result: Result<Option<T>, Failed>,
        encode: impl FnOnce(T) -> Option<Vec<u8>>,
    ) {
        if platform.conversion_failed() {
            return self.viewer_write_code(owner, 8);
        }
        match result {
            Ok(Some(value)) => self.viewer_write_payload(owner, encode(value), false),
            Ok(None) => self.viewer_write_code(owner, 0),
            Err(error) => self.viewer_write_failure(owner, command, error, false),
        }
    }

    pub(super) fn finish_review_confirmation(
        &mut self,
        owner: Owner,
        command: &Command,
        next: ReviewConfirmation,
        callbacks: Callbacks,
    ) {
        self.finish(next.invalidated, command, false, Some(callbacks));
        match next.next {
            Ok(ReviewConfirmationNext::Missing) => self.viewer_write_code(owner, 0),
            Ok(ReviewConfirmationNext::Confirmed(review)) => {
                self.viewer_write_payload(owner, codec::activity(&review), false)
            }
            Ok(ReviewConfirmationNext::Recent(read)) => {
                self.queue_viewer_write(owner, Stage::Read(Read::ConfirmReview(read)));
            }
            Ok(ReviewConfirmationNext::Annotations(read)) => {
                self.queue_viewer_write(owner, Stage::Read(Read::ConfirmAnnotations(read)));
            }
            Err(error) => self.viewer_write_failure(owner, command, error.into(), false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_rust_github_core::viewer_writes::{DiffLineSelection, DiffSide};
    use std::time::UNIX_EPOCH;

    #[test]
    fn a_line_confirmation_keeps_the_issuing_revision_across_new_attempts() {
        let selection = DiffCommentLocation::Line(
            DiffLineSelection::new("file".into(), 1, 1, DiffSide::Right, DiffSide::Right).unwrap(),
        );
        let body = "Original draft";
        let revision = DiffRevision {
            id: "pr".into(),
            base: "base".into(),
            head: "old-head".into(),
        };
        let moved = DiffRevision {
            head: "new-head".into(),
            ..revision.clone()
        };
        let sent = |second| UNIX_EPOCH + Duration::from_secs(second);
        let attempt = |revision, body: &str| LineAttempt {
            location: selection.clone(),
            body: body.into(),
            revision,
        };
        let mut lines = LineAttempts::default();
        lines.record(attempt(revision.clone(), body), sent(2));
        assert_eq!(lines.revision(&selection, body, sent(1)), Some(revision));
        lines.record(attempt(moved.clone(), body), sent(4));
        assert_eq!(lines.revision(&selection, body, sent(1)), None);
        assert_eq!(
            lines.revision(&selection, body, sent(3)),
            Some(moved.clone())
        );
        for _ in 1..LINE_ATTEMPT_LIMIT {
            lines.record(attempt(moved.clone(), "Another draft"), sent(5));
        }
        assert_eq!(lines.revision(&selection, body, sent(1)), None);
        assert_eq!(lines.revision(&selection, body, sent(3)), Some(moved));
    }
}
