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

impl ConversationView {
    /// The nearest position to a point, and the first byte of the character
    /// under it. The text under the point wins.
    fn caret(&self, at: Point<Pixels>) -> Option<(Pos, usize)> {
        let registry = self.registry.borrow();
        let distance = |placed: &&super::text::Placed| {
            let b = placed.layout.bounds().intersect(&placed.mask);
            let dy = f32::from((b.top() - at.y).max(at.y - b.bottom())).max(0.);
            let dx = f32::from((b.left() - at.x).max(at.x - b.right())).max(0.);
            (dy, dx)
        };
        let placed = registry.iter().min_by(|a, b| {
            let (a, b) = (distance(a), distance(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })?;
        let text = &self.bodies[placed.card].texts[placed.text].text;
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
                Ok(index) | Err(index) => index.min(text.len()),
            };
            (select::nearer(text, under, at.x.into(), position), under)
        };
        let pos = Pos {
            card: placed.card,
            text: placed.text,
            byte,
        };
        Some((pos, under))
    }

    /// The word under a double click, which ends after its whole cluster.
    fn word_at(&self, pos: Pos, under: usize) -> Range<usize> {
        let text = &self.bodies[pos.card].texts[pos.text].text;
        let bytes = word(text, under);
        let registry = self.registry.borrow();
        let placed = registry
            .iter()
            .find(|placed| (placed.card, placed.text) == (pos.card, pos.text));
        let end = placed.map_or(bytes.end, |placed| {
            select::snap(text, bytes.end, |index| {
                let point = placed.layout.position_for_index(index)?;
                Some((point.x.into(), point.y.into()))
            })
        });
        bytes.start..end
    }

    /// The link whose characters are under a point.
    fn link_at(&self, at: Point<Pixels>) -> Option<(usize, usize, usize)> {
        self.registry.borrow().iter().find_map(|placed| {
            if !placed.layout.bounds().contains(&at) || !placed.mask.contains(&at) {
                return None;
            }
            let index = placed.layout.index_for_position(at).ok()?;
            let links = &self.bodies[placed.card].texts[placed.text].links;
            let link = links.iter().position(|(range, _)| range.contains(&index))?;
            Some((placed.card, placed.text, link))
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
                loop {
                    cx.background_executor().timer(STEP).await;
                    let next = view.update_in(cx, |view, window, cx| {
                        view.list
                            .scroll_by(gpui::px(view.overshoot().clamp(-60., 60.)));
                        view.drag(window, cx);
                    });
                    if next.is_err() {
                        return;
                    }
                }
            }));
        }
    }

    /// The distance between a drag and the list.
    fn overshoot(&self) -> f32 {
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
            let url = self.bodies[card].texts[text].links[link].1.clone();
            self.follow(card, &url, cx);
        } else if pressed.is_none()
            && !dragged
            && let Some((card, details)) = summary
            && self.summary_at(event.position) == summary
        {
            self.toggle(card, details, cx);
        }
    }

    /// The `details` whose summary row holds a point. The chevron, left of
    /// the text, toggles by itself.
    fn summary_at(&self, at: Point<Pixels>) -> Option<(usize, usize)> {
        self.registry.borrow().iter().find_map(|placed| {
            let details = *self.bodies[placed.card].summaries.get(&placed.text)?;
            let bounds = placed.layout.bounds();
            (at.y >= bounds.top()
                && at.y < bounds.bottom()
                && at.x >= bounds.left()
                && placed.mask.contains(&at))
            .then_some((placed.card, details))
        })
    }
}
