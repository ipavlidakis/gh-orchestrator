//! The scroll bar of the document.

use super::{HEADER, NativeDiff};
use crate::view::scroll_bar::{ScrollBar, Scrolls, scroll_bar};
use gpui::{Context, Hsla, IntoElement, Window};

impl NativeDiff {
    pub(super) fn scroll_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        scroll_bar(
            cx.entity(),
            "native-diff-scroll-bar",
            "Diff scroll position",
            self.content(),
            f64::from(self.bounds.size.height),
        )
    }
}

impl Scrolls for NativeDiff {
    fn bar(&self) -> &ScrollBar {
        &self.bar
    }

    fn bar_mut(&mut self) -> &mut ScrollBar {
        &mut self.bar
    }

    fn content(&self) -> (f64, f64) {
        (self.height(), self.scroll)
    }

    fn page(&self, view: f64) -> f64 {
        view - HEADER
    }

    fn scroll_bar_to(&mut self, scroll: f64, cx: &mut Context<Self>) {
        self.scroll_to(scroll, cx);
    }

    fn thumb_color(&self, _: &Window) -> Hsla {
        self.theme.number.into()
    }
}
