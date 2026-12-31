//! Which cards are open. A resolved thread starts folded.
use super::{Anchor, Cards, EXPECTED, NativeDiff};
use crate::state::State;
use gpui::{Context, SharedString};
use pull_request_feature_core::review::Side;
use serde_json::Value;
use std::{collections::BTreeMap, ops::RangeInclusive};

/// The height of a folded card that no measurement knows yet.
const FOLDED: f32 = 40.;

/// Whether a card is open, and the thread state that this belongs to.
pub(super) struct Fold {
    resolved: bool,
    expanded: bool,
}

pub(in super::super) enum Jump {
    Thread(String),
    Lines(String, Side, RangeInclusive<u32>),
}

impl Jump {
    pub(in super::super) fn of(state: &State) -> Option<Self> {
        if let Some(thread) = &state.card_focus {
            return Some(Self::Thread(thread.clone()));
        }
        let target = state.selected.as_ref()?;
        let lines = target.lines?;
        let side = if lines.left { Side::Left } else { Side::Right };
        let lines = lines.first..=lines.last;
        Some(Self::Lines(target.path.clone(), side, lines))
    }

    fn lands_on(&self, card: &Value, path: &str, anchor: &Anchor) -> bool {
        match self {
            Self::Thread(thread) => card["threadId"] == thread.as_str(),
            Self::Lines(file, side, lines) => {
                file == path && *side == anchor.side && lines.contains(&anchor.line)
            }
        }
    }
}

impl Cards {
    pub(super) fn height(&self, id: &str) -> f32 {
        let card = self.contents.get(id);
        let folded = card.is_some_and(|card| card["expanded"] == false);
        let expected = if folded { FOLDED } else { EXPECTED };
        *self.heights.get(id).unwrap_or(&expected)
    }

    /// Opens or folds each card. A resolved thread starts folded. The choice of the person
    /// stays until the thread is resolved or reopened. A jump opens the card that it goes to.
    pub(super) fn fold(&mut self, contents: &mut Value, anchors: &BTreeMap<String, Vec<Anchor>>) {
        let mut landed = false;
        for card in contents.as_array_mut().into_iter().flatten() {
            let Some(id) = card["id"]
                .as_str()
                .map(|id| SharedString::from(id.to_owned()))
            else {
                continue;
            };
            let resolved = card["isResolved"] == true;
            let start = || Fold {
                resolved,
                expanded: !resolved,
            };
            let lands = self.jump.as_ref().is_some_and(|jump| {
                anchors.iter().any(|(path, anchors)| {
                    let mut anchors = anchors.iter().filter(|anchor| anchor.id == id);
                    anchors.any(|anchor| jump.lands_on(card, path, anchor))
                })
            });
            let fold = self.folds.entry(id).or_insert_with(start);
            if fold.resolved != resolved {
                *fold = start();
            }
            fold.expanded |= lands;
            landed |= lands;
            card["expanded"] = fold.expanded.into();
        }
        if landed {
            self.jump = None;
        }
    }
}

impl NativeDiff {
    /// Opens or folds a drawn card, as the person asks.
    pub(super) fn toggle_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let cards = &mut self.cards;
        let (Some(fold), Some(card)) = (cards.folds.get_mut(id), cards.contents.get_mut(id)) else {
            return;
        };
        fold.expanded = !fold.expanded;
        card["expanded"] = fold.expanded.into();
        cx.notify();
    }
}
