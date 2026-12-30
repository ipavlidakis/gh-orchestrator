//! Selection and copy over the texts of many bodies, without a window.

use super::model::Body;
use std::ops::Range;

/// A byte in one text of one card. The order is the reading order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Pos {
    pub card: usize,
    pub text: usize,
    pub byte: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selection {
    /// The part that stays when the pointer moves: a position, a word, or a text.
    pub anchor: Range<Pos>,
    pub head: Pos,
}

impl Selection {
    pub fn range(&self) -> Range<Pos> {
        self.anchor.start.min(self.head)..self.anchor.end.max(self.head)
    }

    /// The selected bytes of a text.
    pub fn in_text(&self, card: usize, text: usize, plain: &str) -> Option<Range<usize>> {
        let Range { start, end } = self.range();
        let here = (card, text);
        if start == end || here < (start.card, start.text) || here > (end.card, end.text) {
            return None;
        }
        let from = if here == (start.card, start.text) {
            start.byte
        } else {
            0
        };
        let to = if here == (end.card, end.text) {
            end.byte
        } else {
            plain.len()
        };
        // Never inside a character, so a slice cannot panic.
        Some(plain.floor_char_boundary(from)..plain.floor_char_boundary(to))
    }

    /// The selected text in reading order. `shown` leaves out closed `details`.
    pub fn copied(
        &self,
        bodies: &[Body],
        shown: impl Fn(usize, &[usize]) -> bool,
    ) -> Option<String> {
        let Range { start, end } = self.range();
        let mut out = String::new();
        let mut last_card = None;
        for (card, body) in bodies
            .iter()
            .enumerate()
            .take(end.card + 1)
            .skip(start.card)
        {
            for (index, text) in body.texts.iter().enumerate() {
                if !shown(card, &text.within) {
                    continue;
                }
                let Some(range) = self.in_text(card, index, &text.text) else {
                    continue;
                };
                // A selection that only touches a text adds nothing from it.
                if range.is_empty() && !text.text.is_empty() {
                    continue;
                }
                if let Some(last) = last_card {
                    out.push_str(if last == card { text.before } else { "\n\n" });
                }
                out.push_str(&text.text[range]);
                last_card = Some(card);
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// The boundary that is nearer to `x`: the start of the character at `floor`,
/// or its end.
pub(super) fn nearer(
    text: &str,
    floor: usize,
    x: f32,
    position: impl Fn(usize) -> Option<(f32, f32)>,
) -> usize {
    let Some(character) = text.get(floor..).and_then(|rest| rest.chars().next()) else {
        return floor.min(text.len());
    };
    let next = snap(text, floor + character.len_utf8(), &position);
    match (position(floor), position(next)) {
        // The next boundary is on the same row.
        (Some((left, row)), Some((right, other))) if row == other && x > (left + right) / 2. => {
            next
        }
        _ => floor,
    }
}

/// The end of the shaped cluster that holds a byte, or the byte itself when
/// it starts one. The shaper reports the end of a cluster for every boundary
/// inside it, so this needs no Unicode tables.
pub(super) fn snap(
    text: &str,
    mut at: usize,
    position: impl Fn(usize) -> Option<(f32, f32)>,
) -> usize {
    // GPUI reports one position for much of a right-to-left run, so a cluster
    // cannot be told from a run there.
    if text.chars().any(right_to_left) {
        return at.min(text.len());
    }
    while let Some(character) = text.get(at..).and_then(|rest| rest.chars().next()) {
        let next = at + character.len_utf8();
        if position(at).is_none() || position(at) != position(next) {
            break;
        }
        at = next;
    }
    at.min(text.len())
}

/// Hebrew, Arabic and the other scripts that run right to left.
fn right_to_left(character: char) -> bool {
    matches!(u32::from(character), 0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff)
}
