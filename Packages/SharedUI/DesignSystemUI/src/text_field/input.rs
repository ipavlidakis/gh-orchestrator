//! What the platform input methods ask of a field. Ranges count UTF-16 units.

use super::{
    TextField,
    editor::{from_utf16, to_utf16},
};
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use std::ops::Range;

impl TextField {
    fn units(&self, range: Range<usize>) -> Range<usize> {
        to_utf16(self.editor.text(), range.start)..to_utf16(self.editor.text(), range.end)
    }

    fn bytes(&self, range: Range<usize>) -> Range<usize> {
        from_utf16(self.editor.text(), range.start)..from_utf16(self.editor.text(), range.end)
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.bytes(range);
        actual.replace(self.units(range.clone()));
        self.editor.text().get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.units(self.editor.selection()),
            reversed: self.editor.reversed(),
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.bytes(range);
        self.editor.select(range);
        self.changed(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(to_utf16(self.editor.text(), self.editor.text().len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor.marked().map(|range| self.units(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.unmark();
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Enter as the text of its key. One line has no break, and more lines
        // get theirs from the binding.
        if matches!(text, "\n" | "\r" | "\r\n") {
            return;
        }
        let range = range.map(|range| self.bytes(range));
        self.edit(window, cx, |editor| editor.replace(range, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.bytes(range));
        self.edit(window, cx, |editor| editor.compose(range, text, selected));
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.bounds_of(range, bounds)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.units_at(point))
    }
}
