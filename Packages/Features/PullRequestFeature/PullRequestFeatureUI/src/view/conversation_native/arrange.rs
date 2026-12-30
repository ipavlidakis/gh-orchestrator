//! Which rows of each card the list holds.

use super::{
    ConversationView,
    model::{Shows, row::CARD},
    rows,
};
use std::collections::HashMap;

impl ConversationView {
    /// Whether a card or thread is open now.
    pub(super) fn card_open(&self, card: usize) -> bool {
        let row = self.bodies[card].row.as_ref();
        row.is_none_or(|parts| self.is_open(card, CARD, parts.chevron.is_none() || parts.row.open))
    }

    /// Gives each card the rows that it shows: all, its header, or none below
    /// a closed card.
    pub(super) fn arrange(&mut self) {
        let mut shows = Vec::with_capacity(self.bodies.len());
        // The rows above come first in the list.
        let mut above = HashMap::new();
        for (card, body) in self.bodies.iter().enumerate() {
            let parts = body.row.as_ref();
            let hidden = parts
                .and_then(|parts| parts.row.parent.as_deref())
                .and_then(|parent| above.get(parent))
                .is_some_and(|&closed: &bool| closed);
            let closed = !self.card_open(card);
            if let Some(parts) = parts {
                above.insert(parts.id.as_str(), hidden || closed);
            }
            shows.push(match (hidden, closed) {
                (true, _) => Shows::Hidden,
                (false, true) => Shows::Header,
                (false, false) => Shows::All,
            });
        }
        // From the end, so the rows before a change keep their places.
        for (card, shows) in shows.into_iter().enumerate().rev() {
            if self.bodies[card].shows == shows {
                continue;
            }
            let old = self.rows(card);
            self.bodies[card].shows = shows;
            self.list.splice(old, rows::count(&self.bodies[card]));
        }
    }
}
