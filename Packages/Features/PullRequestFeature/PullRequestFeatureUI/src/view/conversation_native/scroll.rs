//! Scrolls the list of comments, by the keys and by its scroll bar.

use super::ConversationView;
use crate::view::scroll_bar::{ScrollBar, Scrolls, scroll_bar};
use gh_design_system::Palette;
use gpui::{Context, Hsla, IntoElement, KeyDownEvent, ListOffset, Window, point, px};

/// The distance that an arrow key scrolls.
pub(super) const LINE_STEP: f32 = 40.;
/// The height of a row that has not drawn yet, for the size of the thumb.
// ponytail: the thumb settles as the rows are drawn. `measure_all` would be exact, and
// would shape the whole conversation before the first frame.
const ROW: f32 = 60.;

impl ConversationView {
    pub(super) fn estimate_heights(&mut self) {
        self.list = self.list.clone().with_uniform_item_height(px(ROW));
    }

    pub(super) fn scroll_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        scroll_bar(
            cx.entity(),
            "viewer-conversation-scroll-bar",
            "Conversation scroll position",
            self.content(),
            f64::from(self.list.viewport_bounds().size.height),
        )
    }

    pub fn scroll_by(&mut self, distance: f32, cx: &mut Context<Self>) {
        self.list.scroll_by(px(distance));
        cx.notify();
    }

    /// Scrolls by nearly the height of the view.
    pub(super) fn page_by(&mut self, direction: f32, cx: &mut Context<Self>) {
        let height = f32::from(self.list.viewport_bounds().size.height);
        self.scroll_by(direction * (height - LINE_STEP).max(LINE_STEP), cx);
    }

    /// The keys that scroll. Space is the `Press` action of the app.
    pub(super) fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if self.flow || modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        match key {
            "up" => self.scroll_by(-LINE_STEP, cx),
            "down" => self.scroll_by(LINE_STEP, cx),
            "space" if modifiers.shift => self.page_by(-1., cx),
            _ if self.scroll_key(key, cx) => {}
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Page Up, Page Down, Home and End. True means that `key` is one of them.
    pub(in crate::view) fn scroll_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        match key {
            "pageup" => self.page_by(-1., cx),
            "pagedown" => self.page_by(1., cx),
            "home" => {
                self.list.scroll_to(ListOffset::default());
                cx.notify();
            }
            "end" => {
                self.list.scroll_to(ListOffset {
                    item_ix: self.list.item_count(),
                    offset_in_item: px(0.),
                });
                cx.notify();
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests;

impl Scrolls for ConversationView {
    fn bar(&self) -> &ScrollBar {
        &self.bar
    }

    fn bar_mut(&mut self) -> &mut ScrollBar {
        &mut self.bar
    }

    fn content(&self) -> (f64, f64) {
        let end = self.list.max_offset_for_scrollbar().y;
        let height = self.list.viewport_bounds().size.height;
        let scroll = -self.list.scroll_px_offset_for_scrollbar().y;
        (f64::from(end + height), f64::from(scroll))
    }

    fn page(&self, view: f64) -> f64 {
        view - f64::from(LINE_STEP)
    }

    fn scroll_bar_to(&mut self, scroll: f64, cx: &mut Context<Self>) {
        self.list
            .set_offset_from_scrollbar(point(px(0.), px(-scroll as f32)));
        cx.notify();
    }

    fn thumb_color(&self, window: &Window) -> Hsla {
        Palette::for_window(window.appearance(), true)
            .secondary
            .into()
    }

    fn drag_changed(&mut self, dragging: bool) {
        if dragging {
            self.list.scrollbar_drag_started();
        } else {
            self.list.scrollbar_drag_ended();
        }
    }
}
