//! The bars that stand for unmodified lines, their controls, and the lines that they open.
use super::{Body, HEADER, INSET, NativeDiff, headers::header_button};
use crate::{commands::update, state::State};
use gh_design_system::{Palette, icon, label, tooltip, typography};
use gpui::{AnyElement, Div, Role, SharedString, Stateful, div, prelude::*, px};
use pull_request_feature_core::native_diff::{
    EXPAND_LINES, GAP, Gap, Reveals, SEPARATOR_HEIGHT, Toward,
};
use std::{ops::Range, sync::Arc};

/// What the person opened in one file, as the state has it.
#[derive(Default)]
pub(super) struct Opened {
    text: Option<Arc<str>>,
    reveals: Reveals,
    /// The gap and the direction that wait for the file.
    waiting: Option<(Gap, Toward)>,
    loading: bool,
    error: Option<SharedString>,
}

impl Opened {
    /// The text of the file and its opened lines, once both are here.
    pub fn lines(&self) -> Option<(&str, &Reveals)> {
        Some((self.text.as_deref()?, &self.reveals))
    }
}

/// One bar: the gap, its hidden lines, and its top in the body without cards.
struct Bar {
    gap: Gap,
    top: f32,
    /// There is a hunk below the gap.
    below: bool,
}

pub(super) fn skipped(count: u32) -> String {
    let lines = if count == 1 { "line" } else { "lines" };
    format!("{count} unmodified {lines}")
}

impl NativeDiff {
    /// Takes the expansions of the state, and puts their lines in the diffs.
    pub(super) fn sync_expansions(&mut self, state: &State) {
        // The diff of one commit has no head to read files from.
        self.expandable = state.revision.is_some();
        self.opened = state
            .expansions
            .iter()
            .map(|(path, expansion)| {
                let read = state.file_text_read(path);
                let opened = Opened {
                    text: expansion.text.clone(),
                    reveals: expansion.reveals.clone(),
                    waiting: expansion.waiting,
                    loading: read.as_ref().is_some_and(|read| state.loading(read)),
                    error: read
                        .and_then(|read| state.errors.get(&read))
                        .map(SharedString::from),
                };
                (SharedString::from(path), opened)
            })
            .collect();
        let paths: Vec<_> = self.parsed.keys().cloned().collect();
        for path in paths {
            self.expand(&path);
        }
    }

    /// Brings the diff of one file up to date with its expansion. The code on the screen
    /// stays at its place.
    pub(super) fn expand(&mut self, path: &SharedString) {
        let Some(parsed) = self.parsed.get(path) else {
            return;
        };
        if parsed.base.is_none() {
            return;
        }
        let want = self.opened.get(path).and_then(Opened::lines);
        let want = want.map(|(_, reveals)| reveals);
        if parsed.applied.as_ref() == want {
            return;
        }
        // Lines that appear above the view must not move the code in it.
        let anchor = self.file(path).and_then(|index| {
            (self.scroll > 0. && self.file_at(self.scroll) == Some(index))
                .then(|| self.line_below_change(index, want))?
        });
        self.styles.remove(path);
        // The selection counts the drawn lines.
        self.text.take_if(|text| text.path == *path);
        let (split, hide, wrap) = (self.split, self.hide_whitespace, self.wrap_view());
        self.arrange(|view| {
            if let Some(parsed) = view.parsed.get_mut(path) {
                let opened = view.opened.get(path).and_then(Opened::lines);
                parsed.lay_out(split, hide, wrap, opened);
            }
        });
        if let Some((index, address, rest)) = anchor
            && let Body::Diff(diff, layout) = &self.files[index].body
            && let Some(line) = layout.line_of(diff, address.0, address.1)
        {
            self.scroll += self.line_y(index, layout.top(line)) - HEADER + rest;
        }
    }

    /// The first line in the view, if the gap that changes is above the view.
    fn line_below_change(
        &self,
        index: usize,
        reveals: Option<&Reveals>,
    ) -> Option<(usize, super::lines::Address, f64)> {
        let file = &self.files[index];
        let old = self.parsed[&file.path].applied.as_ref();
        let added = |lines: &&Range<u32>| !old.is_some_and(|old| old.contains(lines));
        let bar = bars(file).into_iter().find(|bar| {
            let end = bar.gap.start + bar.gap.size;
            let mut new = reveals.into_iter().flatten().filter(added);
            new.any(|lines| lines.start < end && bar.gap.start < lines.end)
        })?;
        let super::cards::Place::Line(y) = file.place(self.scroll - self.tops[index]) else {
            return None;
        };
        let Body::Diff(diff, layout) = &file.body else {
            return None;
        };
        if f64::from(bar.top + SEPARATOR_HEIGHT) > y {
            return None;
        }
        let line = layout.nearest(y as f32);
        let address = layout
            .address(diff, line, 0)
            .or(layout.address(diff, line, 1))?;
        Some((index, address, y - f64::from(layout.top(line))))
    }

    /// The visible bars of one file, at their positions in the view.
    pub(super) fn separators(&self, index: usize, end: f64, p: Palette) -> Vec<AnyElement> {
        let file = &self.files[index];
        if file.collapsed {
            return Vec::new();
        }
        bars(file)
            .into_iter()
            .filter_map(|bar| {
                // A file card at the top of the body is above the first bar, not below it.
                let y = self.line_y(index, bar.top + 1.) - 1.;
                (y < end && y + f64::from(SEPARATOR_HEIGHT) > 0.)
                    .then(|| self.separator(index, bar, y, p))
            })
            .collect()
    }

    fn separator(&self, index: usize, bar: Bar, y: f64, p: Palette) -> AnyElement {
        let file = &self.files[index];
        let opened = self.opened.get(&file.path);
        let loading = opened.is_some_and(|opened| opened.loading);
        let here = |opened: &&Opened| {
            opened
                .waiting
                .is_some_and(|(gap, _)| gap.index == bar.gap.index)
        };
        let waiting = opened.filter(here);
        let error = waiting.and_then(|opened| opened.error.clone());
        let count = skipped(bar.gap.size);
        let text: SharedString = match &error {
            Some(error) => error.clone(),
            None if loading && waiting.is_some() => "Loading lines…".into(),
            None => count.clone().into(),
        };
        let (color, hover) = (self.theme.number, self.theme.text);
        let base = self.theme.base;
        let control = |name: &str, id: &str, toward: Toward| -> Stateful<Div> {
            let (viewer, path) = (self.viewer, file.path.clone());
            let id = SharedString::from(format!("native-diff-gap-{index}-{}-{id}", bar.gap.index));
            let name = SharedString::from(format!("{name}, {count}"));
            let gap = bar.gap;
            header_button(id, name, !loading, move |cx| {
                update(viewer, cx, |view| {
                    view.state.expand_lines(&path, gap, toward)
                });
            })
            .h_full()
            .flex_none()
            .justify_center()
            .cursor_pointer()
            .border_2()
            .border_color(p.accent.opacity(0.))
            .focus_visible(move |style| style.border_color(p.accent))
        };
        let more = bar.gap.size.min(EXPAND_LINES);
        let lines = if more == 1 { "line" } else { "lines" };
        let arrow = |direction: &str, symbol: &'static str, toward| {
            let name = format!("Expand {more} {lines}{direction}");
            let button = control(&name, symbol, toward)
                .w(px(SEPARATOR_HEIGHT))
                .child(icon(symbol, color).points(11));
            div()
                .h_full()
                .flex_none()
                .border_r_2()
                .border_color(base)
                .child(tooltip(button, SharedString::from(name.clone()), p))
        };
        let (first, chunked) = (bar.gap.start == 1, bar.gap.size > EXPAND_LINES);
        let mut arrows = Vec::new();
        match (chunked, first, bar.below) {
            _ if !self.expandable => {}
            (false, false, true) => {
                arrows.push(arrow("", "chevron.up.chevron.down", Toward::Both));
            }
            _ => {
                if !first && (chunked || !bar.below) {
                    arrows.push(arrow(" down", "chevron.down", Toward::Start));
                }
                if bar.below {
                    arrows.push(arrow(" up", "chevron.up", Toward::End));
                }
            }
        }
        let link = |name: &'static str, spoken: &str, toward| {
            control(spoken, name, toward)
                .px(px(8.))
                .child(label(name, typography::METADATA, color))
                .hover(move |style| style.text_color(hover).underline())
        };
        let retry = waiting
            .filter(|_| error.is_some())
            .and_then(|opened| opened.waiting)
            .map(|(_, toward)| link("Retry", "Retry", toward));
        let all = (self.expandable && chunked && error.is_none())
            .then(|| link("Expand all", "Expand all lines", Toward::All));
        let text_color = match error {
            Some(_) => self.theme.deletion.mark,
            None => color,
        };
        div()
            .id(SharedString::from(format!(
                "native-diff-gap-{index}-{}",
                bar.gap.index
            )))
            .role(Role::Group)
            .aria_label(text.clone())
            .absolute()
            .left(INSET)
            .right(INSET)
            .top(px(y as f32))
            .h(px(SEPARATOR_HEIGHT))
            .flex()
            .items_center()
            .overflow_hidden()
            .bg(self.theme.separator)
            .children(arrows)
            .child(
                label(text, typography::METADATA, text_color)
                    .pl(px(8.))
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis(),
            )
            .child(div().flex_1())
            .children(retry)
            .children(all)
            .into_any_element()
    }
}

fn bars(file: &super::File) -> Vec<Bar> {
    let Body::Diff(diff, layout) = &file.body else {
        return Vec::new();
    };
    let mut bars: Vec<_> = diff
        .hunks
        .iter()
        .zip(&layout.bands)
        .filter(|(hunk, _)| hunk.skipped > 0)
        .map(|(hunk, band)| Bar {
            gap: hunk.gap,
            top: band.top - GAP - SEPARATOR_HEIGHT,
            below: true,
        })
        .collect();
    bars.extend(diff.trailing.zip(layout.trailing).map(|(gap, top)| Bar {
        gap,
        top,
        below: false,
    }));
    bars
}
