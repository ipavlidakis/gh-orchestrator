//! Follows the pointer over the drawn texts.

use super::{
    ConversationView,
    select::{self, Pos, Selection},
};
use crate::view::native_diff::text::word;
use gpui::{
    Context, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, Window,
};
use std::ops::Range;
use std::time::Duration;

/// The time between two steps of a scroll that a drag causes.
const STEP: Duration = Duration::from_millis(16);

#[derive(Default)]
pub(super) struct Pointer {
    dragging: bool,
    at: Point<Pixels>,
    scrolling: Option<Task<()>>,
    pub over_link: bool,
    /// The link under the press, to open on release.
    pressed: Option<(usize, usize, usize)>,
    summary: Option<(usize, usize)>,
}

impl Pointer {
    #[cfg(test)]
    pub fn scrolling(&self) -> bool {
        self.scrolling.is_some()
    }

    /// Ends a press and a drag whose targets are gone.
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

impl ConversationView {
    /// The nearest position to a point, and the first byte of the character
    /// under it. The text under the point wins.
    pub(super) fn caret(&self, at: Point<Pixels>) -> Option<(Pos, usize)> {
        let registry = self.registry.borrow();
        let distance = |placed: &super::text::Placed| {
            let b = placed.layout.bounds().intersect(&placed.mask);
            let dy = f32::from((b.top() - at.y).max(at.y - b.bottom())).max(0.);
            let dx = f32::from((b.left() - at.x).max(at.x - b.right())).max(0.);
            (dy, dx)
        };
        let (&(card, index), placed) = registry.iter().min_by(|(_, a), (_, b)| {
            let (a, b) = (distance(a), distance(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let text = &self.bodies.get(card)?.texts.get(index)?.text;
        let bounds = placed.layout.bounds();
        let position = |index| {
            let point = placed.layout.position_for_index(index)?;
            Some((point.x.into(), point.y.into()))
        };
        let (byte, under) = if at.y < bounds.top() {
            (0, 0)
        } else if at.y > bounds.bottom() {
            (text.len(), text.len())
        } else {
            let under = match placed.layout.index_for_position(at) {
                Ok(index) | Err(index) => text.floor_char_boundary(index),
            };
            (select::nearer(text, under, at.x.into(), position), under)
        };
        let pos = Pos {
            card,
            text: index,
            byte,
        };
        Some((pos, under))
    }

    /// The word under a double click, which ends after its whole cluster.
    pub(super) fn word_at(&self, pos: Pos, under: usize) -> Range<usize> {
        let text = &self.bodies[pos.card].texts[pos.text].text;
        let bytes = word(text, under);
        let registry = self.registry.borrow();
        let placed = registry.get(&(pos.card, pos.text));
        let end = placed.map_or(bytes.end, |placed| {
            select::snap(text, bytes.end, |index| {
                let point = placed.layout.position_for_index(index)?;
                Some((point.x.into(), point.y.into()))
            })
        });
        bytes.start..end
    }

    /// The link whose characters are under a point.
    pub(super) fn link_at(&self, at: Point<Pixels>) -> Option<(usize, usize, usize)> {
        let registry = self.registry.borrow();
        registry.iter().find_map(|(&(card, text), placed)| {
            if !placed.layout.bounds().contains(&at) || !placed.mask.contains(&at) {
                return None;
            }
            let index = placed.layout.index_for_position(at).ok()?;
            let links = &self.bodies.get(card)?.texts.get(text)?.links;
            let link = links.iter().position(|(range, _)| range.contains(&index))?;
            Some((card, text, link))
        })
    }

    pub(super) fn press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.keyboard = None;
        self.pointer.pressed = self.link_at(event.position);
        self.pointer.summary = (event.click_count < 2)
            .then(|| self.summary_at(event.position))
            .flatten();
        let Some((caret, under)) = self.caret(event.position) else {
            return;
        };
        self.pointer.dragging = true;
        self.pointer.at = event.position;
        if event.modifiers.shift
            && let Some(selection) = &mut self.selection
        {
            selection.head = caret;
        } else {
            let text = &self.bodies[caret.card].texts[caret.text].text;
            let bytes = match event.click_count {
                0 | 1 => caret.byte..caret.byte,
                2 => self.word_at(caret, under),
                _ => 0..text.len(),
            };
            let at = |byte| Pos { byte, ..caret };
            self.selection = Some(Selection {
                anchor: at(bytes.start)..at(bytes.end),
                head: at(if event.click_count > 1 {
                    bytes.end
                } else {
                    caret.byte
                }),
            });
        }
        cx.notify();
    }

    pub(super) fn moved(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The button can go up outside the window.
        if event.pressed_button != Some(MouseButton::Left) {
            self.stop();
        }
        if self.pointer.dragging {
            self.pointer.at = event.position;
            self.drag(window, cx);
        }
        let over = self.link_at(event.position).is_some();
        if over != self.pointer.over_link {
            self.pointer.over_link = over;
            cx.notify();
        }
    }

    fn drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.pointer.at;
        let caret = self.caret(at).map(|(caret, _)| caret);
        if let (Some(selection), Some(caret)) = (&mut self.selection, caret) {
            // A double click keeps its word while the pointer is inside it.
            if !(selection.anchor.start..=selection.anchor.end).contains(&caret)
                || selection.anchor.start == selection.anchor.end
            {
                selection.head = caret;
            }
        }
        cx.notify();
        if self.overshoot() == 0. {
            self.pointer.scrolling = None;
        } else if self.pointer.scrolling.is_none() {
            self.pointer.scrolling = Some(cx.spawn_in(window, async |view, cx| {
                let mut last = None;
                loop {
                    cx.background_executor().timer(STEP).await;
                    let next = view.update_in(cx, |view, window, cx| {
                        let top = view.list.logical_scroll_top();
                        let top = (top.item_ix, top.offset_in_item);
                        // The list is at its end, so there is nothing to draw.
                        if last.replace(top) == Some(top) {
                            view.pointer.scrolling = None;
                            return false;
                        }
                        view.list
                            .scroll_by(gpui::px(view.overshoot().clamp(-60., 60.)));
                        view.drag(window, cx);
                        true
                    });
                    if !matches!(next, Ok(true)) {
                        return;
                    }
                }
            }));
        }
    }

    /// The distance between a drag and the list.
    fn overshoot(&self) -> f32 {
        if self.flow {
            return 0.; // The view around it scrolls, not this one.
        }
        let bounds = self.list.viewport_bounds();
        let y = self.pointer.at.y;
        f32::from(y - bounds.top()).min(0.) + f32::from(y - bounds.bottom()).max(0.)
    }

    fn stop(&mut self) {
        self.pointer.dragging = false;
        self.pointer.scrolling = None;
    }

    pub(super) fn release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.stop();
        let pressed = self.pointer.pressed.take();
        let summary = self.pointer.summary.take();
        let dragged = self
            .selection
            .as_ref()
            .is_some_and(|selection| !selection.range().is_empty());
        if let Some((card, text, link)) = pressed
            && !dragged
            && self.link_at(event.position) == pressed
        {
            if let Some(url) = self.url((card, text, link)) {
                self.follow(card, &url, cx);
            }
        } else if pressed.is_none()
            && !dragged
            && let Some((card, details)) = summary
            && self.summary_at(event.position) == summary
        {
            self.toggle(card, details, cx);
        }
        if dragged {
            self.write_primary(cx);
        }
    }

    /// The `details` whose summary row holds a point. The chevron, left of
    /// the text, toggles by itself.
    fn summary_at(&self, at: Point<Pixels>) -> Option<(usize, usize)> {
        let registry = self.registry.borrow();
        registry.iter().find_map(|(&(card, text), placed)| {
            let details = *self.bodies.get(card)?.summaries.get(&text)?;
            let bounds = placed.layout.bounds();
            (at.y >= bounds.top()
                && at.y < bounds.bottom()
                && at.x >= bounds.left()
                && placed.mask.contains(&at))
            .then_some((card, details))
        })
    }
}
