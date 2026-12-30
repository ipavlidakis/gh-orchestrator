//! The comment cards of the diff. AppKit draws a card, and GPUI places it between two lines.
use super::{Body, File, HEADER, INSET, MESSAGE, NativeDiff};
use crate::commands::commands;
use gpui::{
    Bounds, Context, Focusable, NativeView, Pixels, RenderImage, SharedString, Task, Window, div,
    fill, img, point, prelude::*, px, size,
};
use pull_request_feature_core::{document, native_diff::LINE_HEIGHT, review::Side, state::State};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
    time::Duration,
};

/// The height of a card that no measurement knows yet.
const EXPECTED: f32 = 180.;
/// The time without movement before the views replace the pictures.
const REST: Duration = Duration::from_millis(150);
/// Cards outside the view that one frame may build.
const AHEAD: usize = 2;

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
    /// Cards with a height for older contents or another width.
    stale: BTreeSet<SharedString>,
    /// The views, and whether they show that the line is not in the diff.
    views: BTreeMap<SharedString, (NativeView, bool)>,
    /// Pictures of the cards while the document moves. AppKit and Metal can show a change in
    /// different frames, but a picture is part of the same frame as the code.
    pub pictures: BTreeMap<SharedString, Arc<RenderImage>>,
    moving: Option<Task<()>>,
    /// The width of the view that the heights belong to.
    pub width: f32,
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
                .map_or(0., |slot| f64::from(slot.at + slot.shift) + offset),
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
                (below.is_some() || !anchor.line_only).then(|| Slot {
                    id: anchor.id.clone(),
                    at: below.unwrap_or(0.),
                    shift: 0.,
                    height: *self.heights.get(&anchor.id).unwrap_or(&EXPECTED),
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

    /// Measures a card again in the next frame.
    pub fn resized(&mut self, id: &str) {
        self.stale.insert(SharedString::from(id));
    }
}

impl NativeDiff {
    pub(super) fn sync_cards(&mut self, state: &State, paths: &[String], cx: &mut Context<Self>) {
        let host = commands(cx).native_host;
        if host.drawn {
            return; // No host builds its cards, so none may keep a space.
        }
        let (anchors, contents) = document::inline_cards(state, paths, host.relative_time);
        (host.cards)(self.viewer, state.file_document, &contents);
        let mut rows = BTreeMap::new();
        for card in contents.as_array().into_iter().flatten() {
            if let Some(id) = card["id"].as_str() {
                rows.insert(SharedString::from(id), card.clone());
            }
        }
        let cards = &mut self.cards;
        for (id, card) in &rows {
            if cards.contents.get(id) != Some(card) {
                cards.stale.insert(id.clone());
            }
        }
        cards.contents = rows;
        cards
            .heights
            .retain(|id, _| cards.contents.contains_key(id));
        cards.stale.retain(|id| cards.contents.contains_key(id));
        cards.anchors.clear();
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
            cards.anchors.entry(text("path")).or_default().push(row);
        }
    }

    /// Shows pictures of the cards until the document rests.
    pub(super) fn cards_move(&mut self, cx: &mut Context<Self>) {
        if self.cards.contents.is_empty() {
            return;
        }
        self.cards.moving = Some(cx.spawn(async |view, cx| {
            cx.background_executor().timer(REST).await;
            let _ = view.update(cx, |view, cx| {
                view.cards.moving = None;
                cx.notify();
            });
        }));
    }

    fn draw_pictures(&mut self, height: f64, window: &mut Window, cx: &mut Context<Self>) {
        let mut pictures = std::mem::take(&mut self.cards.pictures);
        let mut current = BTreeMap::new();
        if self.cards.moving.is_some() {
            let host = commands(cx).native_host;
            for (index, _, slot) in self.visible_slots(0., height) {
                let size = [self.card_columns(index, slot.column).1, slot.height];
                let picture = pictures.remove(&slot.id).or_else(|| {
                    (host.draw_card)(self.viewer, &slot.id, size, window.scale_factor())
                });
                if let Some(picture) = picture {
                    current.insert(slot.id.clone(), picture);
                }
            }
        }
        for picture in pictures.into_values() {
            let _ = window.drop_image(picture);
        }
        self.cards.pictures = current;
    }

    /// Moves the document, or the code below the card, for a scroll on a card.
    pub fn card_scroll(&mut self, id: &str, (x, y): (f64, f64), cx: &mut Context<Self>) {
        let has = |file: &File| file.slots.iter().any(|slot| slot.id == id);
        if x.abs() <= y.abs() {
            self.scroll_to(self.scroll - y, cx);
        } else if let Some(index) = self.files.iter().position(has) {
            self.pan(index, x as f32, cx);
        }
    }

    pub fn card_resized(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cards.resized(id);
        cx.notify();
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

    /// Builds and measures the cards in and near the view, and releases distant ones.
    fn mount_cards(&mut self, height: f64, window: &mut Window, cx: &mut Context<Self>) {
        let width = f32::from(self.bounds.size.width);
        if self.cards.width != width {
            self.cards.width = width;
            self.cards.stale.extend(self.cards.contents.keys().cloned());
        }
        let host = commands(cx).native_host;
        let (mut ahead, mut near, mut wanted) = (0, BTreeSet::new(), Vec::new());
        for (index, y, slot) in self.visible_slots(-2. * height, 3. * height) {
            near.insert(slot.id.clone());
            let visible = y < height && y + f64::from(slot.height) > 0.;
            let ready = !self.cards.stale.contains(&slot.id)
                && self
                    .cards
                    .views
                    .get(&slot.id)
                    .is_some_and(|view| view.1 == slot.file_level);
            if !ready && (visible || y > -height && y < 2. * height) {
                ahead += usize::from(!visible);
                if visible || ahead <= AHEAD {
                    let width = self.card_columns(index, slot.column).1;
                    wanted.push((slot.id.clone(), slot.file_level, width));
                }
            }
        }
        self.cards.views.retain(|id, _| {
            let keep = near.contains(id);
            if !keep {
                (host.drop_card)(self.viewer, id);
            }
            keep
        });
        if wanted.is_empty() {
            return;
        }
        let mut built = false;
        for (id, file_level, width) in wanted {
            let mut view = self.cards.views.remove(&id).map(|(view, _)| view);
            let card = (self.viewer, id.as_ref(), file_level);
            // A card that the host cannot build keeps its space until another frame.
            self.cards.stale.remove(&id);
            self.cards.pictures.remove(&id);
            if let Some(height) = (host.card)(card, width, &mut view, window, cx) {
                self.cards.heights.insert(id.clone(), height);
                built = true;
            }
            if let Some(view) = view {
                self.cards.views.insert(id, (view, file_level));
            }
        }
        if !built {
            return;
        }
        self.arrange(|_| {});
        // The new heights can bring other cards near.
        cx.defer_in(window, |_, _, cx| cx.notify());
    }

    pub(super) fn paint_slots(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let width = bounds.size.width - INSET * 2.;
        for (_, y, slot) in self.visible_slots(0., f64::from(bounds.size.height)) {
            let origin = bounds.origin + point(INSET, px(y as f32));
            let space = Bounds::new(origin, size(width, px(slot.height)));
            window.paint_quad(fill(space, self.theme.slot));
        }
    }

    /// The visible cards and their files, at positions in the view.
    pub(super) fn cards(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<(usize, gpui::AnyElement)> {
        let height = f64::from(self.bounds.size.height);
        if height == 0. {
            return Vec::new();
        }
        self.mount_cards(height, window, cx);
        self.draw_pictures(height, window, cx);
        self.visible_slots(0., height)
            .filter_map(|(index, y, slot)| {
                let view = self.cards.views.get(&slot.id)?.0.clone();
                let (left, width) = self.card_columns(index, slot.column);
                let place = div()
                    .absolute()
                    .left(px(left))
                    .top(px(y as f32))
                    .w(px(width))
                    .h(px(slot.height));
                let picture = self.cards.pictures.get(&slot.id).map(|picture| {
                    div()
                        .absolute()
                        .inset_0()
                        .bg(self.theme.slot)
                        .child(img(picture.clone()).size_full())
                });
                // Tab goes to the card, and the card gives the focus to its first control.
                let focus = view.focus_handle(cx).tab_stop(true);
                let view = view.into_element().track_focus(&focus);
                let card = place.child(view).children(picture);
                Some((index, card.into_any_element()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pull_request_feature_core::native_diff::{FileDiff, Layout};

    fn file(body: Body) -> File {
        let mut cards = Cards::default();
        let anchor = |id: &str, line, line_only| Anchor {
            id: SharedString::from(id.to_owned()),
            side: Side::Right,
            line,
            line_only,
        };
        let anchors = vec![
            anchor("last", 3, false),
            anchor("first", 1, false),
            anchor("outdated", 0, false),
            anchor("second on 1", 1, false),
            anchor("pending, not in the diff", 9, true),
        ];
        cards.anchors.insert("a".into(), anchors);
        cards.heights.insert("first".into(), 50.);
        let slots = cards.slots("a", &body);
        File {
            path: "a".into(),
            additions: 0,
            deletions: 0,
            viewed: false,
            pending: false,
            retry: false,
            error: None,
            collapsed: false,
            empty: "".into(),
            body,
            slots,
        }
    }

    #[test]
    fn cards_take_space_between_the_lines_and_keep_the_place_in_the_view() {
        let diff = FileDiff::parse("@@ -1,3 +1,3 @@\n a\n b\n c").unwrap();
        let layout = Layout::new(&diff, false);
        let file = file(Body::Diff(Arc::new(diff), Arc::new(layout)));
        let ids: Vec<_> = file.slots.iter().map(|slot| slot.id.as_ref()).collect();
        assert_eq!(ids, ["outdated", "first", "second on 1", "last"]);
        assert!(file.slots[0].file_level && !file.slots[1].file_level);
        let parts: Vec<_> = file.parts().collect();
        assert_eq!(
            parts,
            [
                (180., 0. ..20.),
                (180. + 50. + 180., 20. ..60.),
                (3. * 180. + 50., 60. ..68.)
            ]
        );
        for y in [0., 100., 185., 210., 300., 500., file.height() - 1.] {
            assert_eq!(file.position(&file.place(y)), y);
        }
    }

    #[test]
    fn a_file_without_lines_shows_only_the_cards_of_the_file() {
        let file = file(Body::Message("Binary".into()));
        assert_eq!(file.slots.len(), 4);
        assert!(
            file.slots
                .iter()
                .all(|slot| slot.file_level && slot.at == 0.)
        );
    }
}
