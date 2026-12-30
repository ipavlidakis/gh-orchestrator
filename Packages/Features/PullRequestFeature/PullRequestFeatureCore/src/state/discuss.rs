//! A new comment on the pull request.

/// Why a viewer that outlived its session sends nothing.
pub const ENDED: &str = "The sign-in ended or the account changed. Nothing can be sent from this window. Copy your text, then open the pull request again.";

use super::*;
use crate::review::{Action, Target};
use std::collections::BTreeSet;

impl State {
    /// Why the person cannot comment on the pull request, as far as the last read shows.
    pub fn comment_block(&self) -> Option<&'static str> {
        if self.ended {
            return Some(ENDED);
        }
        let Some(summary) = &self.summary else {
            return Some("The pull request is not loaded yet.");
        };
        if self.errors.contains_key(&Resource::Summary) {
            return Some("GitHub could not be reached. Refresh to try again.");
        }
        if summary.is_read_only() {
            return Some("This pull request is archived. It takes no comments.");
        }
        if summary.locked != Some(false) && !self.can_write() {
            return Some("This conversation is locked. Only collaborators can comment.");
        }
        summary
            .id
            .is_none()
            .then_some("GitHub did not identify this pull request. Refresh to try again.")
    }

    /// Ends the session of this viewer. A change that waits for an answer gets none.
    pub fn end_session(&mut self) {
        self.ended = true;
        self.writes.stop_waiting();
        self.touch_comments();
    }

    /// Opens the composer, also with a block: it shows the reason and keeps the draft.
    pub fn open_comment(&mut self) {
        self.writes.open(Target::Comment);
    }

    pub(super) fn comment_action(&self, known_ids: BTreeSet<String>) -> Option<Action> {
        let pull_request = self.summary.as_ref()?.id.clone()?;
        let body = self.writes.body(&Target::Comment);
        (!body.trim().is_empty()).then(|| Action::comment(pull_request, body.to_owned(), known_ids))
    }
}
