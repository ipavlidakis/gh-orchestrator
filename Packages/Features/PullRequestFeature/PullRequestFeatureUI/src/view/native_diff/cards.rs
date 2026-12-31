//! The comment cards of the diff. Each one stands between two lines.
mod drawn;
mod folds;

use super::{Body, File, HEADER, INSET, MESSAGE, NativeDiff};
use crate::commands::commands;
use crate::view::answers::answers;
use crate::view::conversation_native::CommentMenu;
use folds::Fold;
pub(super) use folds::Jump;
use gpui::{Bounds, Context, Pixels, SharedString, Window, fill, point, px, size};
use pull_request_feature_core::{document, native_diff::LINE_HEIGHT, review::Side, state::State};
use serde_json::Value;
use std::{collections::BTreeMap, ops::Range};

/// The height of a card that no measurement knows yet.
const EXPECTED: f32 = 180.;

/// The space for one card in a file body.
pub(super) struct Slot {
    pub id: SharedString,
    /// The position in the body without cards.
    pub at: f32,
    /// The height of the cards above it in this file.
    shift: f32,
    height: f32,
    file_level: bool,
    /// The column of the line, if the old file is beside the new one.
    pub column: usize,
}

struct Anchor {
    id: SharedString,
    side: Side,
    line: u32,
    line_only: bool,
}

#[derive(Default)]
pub(super) struct Cards {
    anchors: BTreeMap<String, Vec<Anchor>>,
    contents: BTreeMap<SharedString, Value>,
    heights: BTreeMap<SharedString, f32>,
    /// A pending comment whose line is hidden goes below the header, and not away.
    pub keep_lines: bool,
    drawn: drawn::Drawn,
    folds: BTreeMap<SharedString, Fold>,
    /// The comment that a jump goes to, until its card is here.
    pub(super) jump: Option<Jump>,
}

/// The place at the top of the view, which stays there while the document changes.
pub(super) enum Place {
    Line(f64),
    Card(SharedString, f64),
}

impl File {
    /// The height of the lines or of the message, without cards.
    fn lines(&self) -> f32 {
        match &self.body {
            Body::Diff(_, layout) => layout.height,
            Body::Message(_) => MESSAGE as f32,
        }
    }

    pub fn cards_height(&self) -> f64 {
        self.slots
            .last()
            .map_or(0., |slot| f64::from(slot.shift + slot.height))
    }

    /// The lines between the cards: the offset of each part, and its range without cards.
    fn parts(&self) -> impl Iterator<Item = (f64, Range<f32>)> {
        let starts = std::iter::once((0., 0.)).chain(
            self.slots
                .iter()
                .map(|slot| (slot.shift + slot.height, slot.at)),
        );
        let ends = self.slots.iter().map(|slot| slot.at);
        starts
            .zip(ends.chain([self.lines()]))
            .map(|((shift, start), end)| (f64::from(shift), start..end))
            .filter(|(_, range)| range.start < range.end)
    }

    pub fn place(&self, y: f64) -> Place {
        for slot in &self.slots {
            let top = f64::from(slot.at + slot.shift);
            if y <= 0. || y < top {
                return Place::Line(y - f64::from(slot.shift));
            }
            if y < top + f64::from(slot.height) {
                return Place::Card(slot.id.clone(), y - top);
            }
        }
        Place::Line(y - self.cards_height())
    }

    pub fn position(&self, place: &Place) -> f64 {
        match place {
            Place::Line(y) => {
                let above = self
                    .slots
                    .iter()
                    .rfind(|slot| *y > 0. && f64::from(slot.at) <= *y);
                y + above.map_or(0., |slot| f64::from(slot.shift + slot.height))
            }
            Place::Card(id, offset) => self
                .slots
                .iter()
                .find(|slot| slot.id == *id)
                // A card that folded is shorter than the place in it.
                .map_or(0., |slot| {
                    f64::from(slot.at + slot.shift) + offset.min(f64::from(slot.height))
                }),
        }
    }
}

impl Cards {
    /// The cards of one file, from the top. Each card is below its line, or below the header.
    pub fn slots(&self, path: &str, body: &Body) -> Vec<Slot> {
        let anchors = self.anchors.get(path).into_iter().flatten();
        let mut slots: Vec<_> = anchors
            .filter_map(|anchor| {
                let below = match body {
                    Body::Diff(diff, layout) if anchor.line > 0 => layout
                        .line_of(diff, anchor.side, anchor.line)
                        .map(|line| layout.top(line) + LINE_HEIGHT),
                    _ => None,
                };
                (below.is_some() || !anchor.line_only || self.keep_lines).then(|| Slot {
                    id: anchor.id.clone(),
                    at: below.unwrap_or(0.),
                    shift: 0.,
                    height: self.height(&anchor.id),
                    file_level: below.is_none(),
                    column: match body {
                        Body::Diff(_, layout) if layout.is_split() => {
                            usize::from(anchor.side == Side::Right)
                        }
                        _ => 0,
                    },
                })
            })
            .collect();
        slots.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut shift = 0.;
        for slot in &mut slots {
            slot.shift = shift;
            shift += slot.height;
        }
        slots
    }

    pub fn name(&self, id: &str) -> String {
        let card = self.contents.get(id);
        card.map_or("", |card| card["label"].as_str().unwrap_or_default())
            .to_owned()
    }
}

impl NativeDiff {
    pub(in super::super) fn set_pictures(
        &mut self,
        pictures: super::super::pictures::Pictures,
        shots: std::rc::Rc<super::super::pictures::Shots>,
    ) {
        self.cards.drawn.bodies.pictures = pictures;
        self.cards.drawn.bodies.shots = shots;
    }

    pub(super) fn sync_cards(&mut self, state: &State, paths: &[String], cx: &mut Context<Self>) {
        let host = commands(cx).native_host;
        let (anchors, mut contents) = document::inline_cards(state, paths, host.relative_time);
        let mut placed = BTreeMap::<String, Vec<Anchor>>::new();
        for anchor in anchors {
            let text = |key: &str| anchor[key].as_str().unwrap_or_default().to_owned();
            let row = Anchor {
                id: text("id").into(),
                side: match anchor["side"] == "deletions" {
                    true => Side::Left,
                    false => Side::Right,
                },
                line: anchor["line"].as_u64().unwrap_or_default() as u32,
                line_only: anchor["lineOnly"] == true,
            };
            placed.entry(text("path")).or_default().push(row);
        }
        self.cards.fold(&mut contents, &placed);
        self.cards.drawn.sync(state, &contents, cx);
        let mut answers = answers(state, self.writes, self.viewer);
        if !host.drawn {
            link_times(&contents, &mut answers.menus);
        }
        self.cards.drawn.bodies.answer(answers, cx);
        let mut rows = BTreeMap::new();
        for card in contents.as_array().into_iter().flatten() {
            if let Some(id) = card["id"].as_str() {
                rows.insert(SharedString::from(id), card.clone());
            }
        }
        let cards = &mut self.cards;
        // The height of a folded card says nothing about the open one.
        for (id, card) in &rows {
            let old = cards.contents.get(id);
            if old.is_some_and(|old| old["expanded"] != card["expanded"]) {
                cards.heights.remove(id);
            }
        }
        cards.contents = rows;
        cards
            .heights
            .retain(|id, _| cards.contents.contains_key(id));
        cards.anchors = placed;
    }

    /// The height that a card took in the last layout.
    fn card_measured(&mut self, id: SharedString, height: f32, cx: &mut Context<Self>) {
        // A card that is first measured with its end in view keeps its end there, so the
        // code below it does not move after a jump into the middle of a file.
        let top = self.file_at(self.scroll).map(|index| {
            let place = self.scroll - self.tops[index];
            self.files[index].place(place)
        });
        let expected = self.cards.height(&id);
        let entered = !self.cards.heights.contains_key(&id)
            && matches!(&top, Some(Place::Card(card, offset)) if *card == id && *offset > 0.);
        if self.cards.heights.insert(id, height) != Some(height) {
            self.arrange(|_| {});
            if entered {
                self.scroll = (self.scroll + f64::from(height - expected)).max(0.);
            }
            cx.notify();
        }
    }

    /// Calls for each part of a file body in a range of the view, with the position of its
    /// first line if no card was above it, and the range of lines without cards.
    pub(super) fn visible_parts(
        &self,
        from: f64,
        to: f64,
    ) -> impl Iterator<Item = (usize, f64, Range<f32>)> {
        let first = self.file_at(self.scroll + from).unwrap_or(self.files.len());
        (first..self.files.len())
            .map(|index| (index, self.tops[index] + HEADER - self.scroll))
            .take_while(move |(_, top)| *top < to)
            .filter(|(index, _)| !self.files[*index].collapsed)
            .flat_map(move |(index, top)| {
                self.files[index].parts().filter_map(move |(shift, range)| {
                    let origin = top + shift;
                    let start = range.start.max((from - origin) as f32);
                    let end = range.end.min((to - origin) as f32);
                    (start < end).then_some((index, origin, start..end))
                })
            })
    }

    /// The cards in a range of the view, with the position of each one.
    pub(super) fn visible_slots(
        &self,
        from: f64,
        to: f64,
    ) -> impl Iterator<Item = (usize, f64, &Slot)> {
        let first = self.file_at(self.scroll + from).unwrap_or(self.files.len());
        (first..self.files.len())
            .map(|index| (index, self.tops[index] + HEADER - self.scroll))
            .take_while(move |(_, top)| *top < to)
            .filter(|(index, _)| !self.files[*index].collapsed)
            .flat_map(move |(index, top)| {
                self.files[index].slots.iter().filter_map(move |slot| {
                    let y = top + f64::from(slot.at + slot.shift);
                    (y < to && y + f64::from(slot.height) > from).then_some((index, y, slot))
                })
            })
    }

    /// The left edge and the width of a card.
    pub(super) fn card_columns(&self, index: usize, column: usize) -> (f32, f32) {
        let view = f32::from(self.bounds.size.width);
        let (left, end) = match &self.files[index].body {
            Body::Diff(diff, layout) => {
                let columns = self.columns(diff, layout);
                let x = columns.x(column);
                (x + columns.gutter, x + columns.width)
            }
            Body::Message(_) => (f32::from(INSET), view - f32::from(INSET)),
        };
        let left = left.ceil();
        let content = end - left;
        (left, content.min((view / 2.).max(480.)).floor())
    }

    pub(super) fn paint_slots(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let width = bounds.size.width - INSET * 2.;
        for (_, y, slot) in self.visible_slots(0., f64::from(bounds.size.height)) {
            let origin = bounds.origin + point(INSET, px(y as f32));
            let space = Bounds::new(origin, size(width, px(slot.height)));
            window.paint_quad(fill(space, self.theme.slot));
        }
    }
}

/// The time of a comment in a card of macOS opens it on GitHub.
fn link_times(cards: &Value, menus: &mut BTreeMap<String, CommentMenu>) {
    let cards = cards.as_array().into_iter().flatten();
    let comments = cards.flat_map(|card| card["comments"].as_array().into_iter().flatten());
    for comment in comments {
        if let Some(menu) = comment["id"].as_str().and_then(|id| menus.get_mut(id)) {
            menu.permalink = true;
        }
    }
}

#[cfg(test)]
mod tests;
