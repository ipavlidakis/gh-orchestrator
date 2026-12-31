//! The place of the document in the view: links, and the change between one and two columns.

use super::{Body, File, HEADER, NativeDiff, cards, lines, separators::Opened};
use crate::{
    commands::update,
    state::{FileFocus, State},
};
use gpui::Context;
use pull_request_feature_core::review::Side;

/// The space between the header and a linked line.
const LINK_SPACE: f64 = 12.;

impl NativeDiff {
    /// Puts the lines in one or two columns, and keeps the line at the top of the view.
    pub(super) fn set_layout(&mut self, split: bool, hide_whitespace: bool) {
        if (self.split, self.hide_whitespace) == (split, hide_whitespace) {
            return;
        }
        self.relayout(|view| {
            // Hidden whitespace changes move the rows, so nothing that counts them stays.
            if view.hide_whitespace != hide_whitespace {
                view.hide_whitespace = hide_whitespace;
                view.cards.keep_lines = hide_whitespace;
                view.styles = Default::default();
                view.lines = None;
            }
            view.split = split;
            view.text = None;
        });
    }

    /// Breaks long lines or not, and keeps the line at the top of the view.
    pub(super) fn set_wrap(&mut self, wrap: bool) {
        if self.wrap != wrap {
            self.relayout(|view| view.wrap = wrap);
        }
    }

    /// The width of the view for the breaks, if lines break. The first frame has no width yet.
    pub(super) fn wrap_view(&self) -> Option<f32> {
        let width = f32::from(self.bounds.size.width);
        (self.wrap && width > 0.).then_some(width)
    }

    /// Lays out all diffs again after a change of their columns. The line at the top stays.
    pub(super) fn relayout(&mut self, change: impl FnOnce(&mut Self)) {
        let top = self.file_at(self.scroll).and_then(|index| {
            let place = self.files[index].place(self.scroll - self.tops[index]);
            let (Body::Diff(diff, layout), cards::Place::Line(y)) =
                (&self.files[index].body, place)
            else {
                return None;
            };
            let line = (y > 0.).then(|| layout.nearest(y as f32))?;
            let address = layout
                .address(diff, line, 0)
                .or(layout.address(diff, line, 1))?;
            Some((index, address, y - f64::from(layout.top(line))))
        });
        change(self);
        let (split, hide, wrap) = (self.split, self.hide_whitespace, self.wrap_view());
        self.arrange(|view| {
            for (path, parsed) in &mut view.parsed {
                parsed.left = 0.;
                let opened = view.opened.get(path).and_then(Opened::lines);
                parsed.lay_out(split, hide, wrap, opened);
            }
        });
        if let Some((index, (side, number), rest)) = top
            && let Body::Diff(diff, layout) = &self.files[index].body
            && let Some(line) = layout.line_of(diff, side, number)
        {
            // The line can have fewer visual lines now.
            let rest = rest.min(f64::from(layout.line_height(line) - 1.));
            self.scroll += self.line_y(index, layout.top(line)) - HEADER + rest;
        }
    }

    /// Aims at the first file that is not folded, in the order of the diff. With all files
    /// folded, that is the first file.
    pub(super) fn choose_start(&mut self, state: &State, cx: &mut Context<Self>) {
        let open = self.files.iter().position(|file| file.open);
        let index = open.unwrap_or(0);
        self.target = (index > 0).then(|| FileFocus {
            path: self.files[index].path.to_string(),
            lines: None,
        });
        if index == 0 {
            self.scroll = 0.;
        }
        // The state reads the diff of its selected file.
        if let Some(path) = open.map(|index| self.files[index].path.clone())
            && (state.selected.as_ref()).is_none_or(|selected| selected.path != *path)
        {
            let viewer = self.viewer;
            cx.defer(move |cx| update(viewer, cx, |view| view.state.shown_mut().start_at(&path)));
        }
    }

    /// Scrolls to the target. A link to lines also selects them, when their patch is here.
    pub(super) fn reveal(&mut self) {
        let Some(target) = &self.target else { return };
        let Some(index) = self.file(&target.path) else {
            return;
        };
        self.scroll = self.tops[index];
        if let Some(lines) = target.lines {
            let file = &self.files[index];
            let side = if lines.left { Side::Left } else { Side::Right };
            if self.is_current(&file.path)
                && let Body::Diff(diff, layout) = &file.body
                && let Some(line) = layout.line_of(diff, side, lines.first)
            {
                let ends = [lines.first, lines.last].map(|number| (side, number));
                self.lines = Some(lines::Selected::new(file.path.clone(), ends));
                self.scroll += self.line_y(index, layout.top(line)) - HEADER - LINK_SPACE;
            }
        }
        // An unread patch above or below can make the document too short for this position.
        let viewport = f64::from(self.bounds.size.height);
        let fits = viewport > 0. && self.scroll + viewport <= self.height();
        let read = |file: &File| self.is_current(&file.path);
        if read(&self.files[index]) && (fits || self.files.iter().all(read)) {
            self.target = None;
        }
    }
}
