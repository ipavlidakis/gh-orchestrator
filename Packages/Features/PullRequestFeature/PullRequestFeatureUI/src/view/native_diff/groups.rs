//! One group for each visible file, for the keyboard and assistive technology: the header, the
//! lines, and then the comment cards.

use super::{Body, FILE_GAP, HEADER, INSET, MESSAGE, NativeDiff};
use gh_design_system::Palette;
use gpui::{AnyElement, Context, Role, SharedString, Window, accesskit, div, prelude::*, px};
use pull_request_feature_core::native_diff::{LINE_HEIGHT, Layout, Row, RowKind};

/// The space above a line that names the lines that the diff does not show.
const SKIPPED: f64 = LINE_HEIGHT as f64;

impl NativeDiff {
    /// The controls of the visible files. The code below them is drawn by one element.
    pub(super) fn groups(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        p: Palette,
    ) -> Vec<AnyElement> {
        let mut cards = self.cards(window, cx);
        let mut button = self.comment_button(p);
        // The first frame has no bounds yet. The window is never smaller than this view.
        let end = f64::from(match self.bounds.size.height {
            px if px > gpui::Pixels::ZERO => px,
            _ => window.viewport_size().height,
        });
        let Some(first) = self.file_at(self.scroll) else {
            return Vec::new();
        };
        (first..self.files.len())
            .take_while(|index| self.tops[*index] - self.scroll < end)
            .map(|index| {
                let file = &self.files[index];
                let start = self.tops[index] - self.scroll;
                let bottom = self.tops[index + 1] - FILE_GAP - self.scroll;
                let top = start.max(0.);
                // The header of the first file stays at the top until the next one pushes it.
                let header = top.min((bottom - HEADER).max(start));
                let below = header + HEADER;
                let (here, others) = cards.drain(..).partition(|(file, _)| *file == index);
                cards = others;
                let here: Vec<(usize, AnyElement)> = here;
                let button = button.take_if(|(file, _)| *file == index);
                let lines = window
                    .is_a11y_active()
                    .then(|| self.describe(index, end, f64::from(window.scale_factor())));
                div()
                    .id(("native-diff-group", index))
                    .role(Role::Group)
                    .aria_label(file.path.clone())
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(top as f32))
                    .h(px((bottom.min(end) - top).max(0.) as f32))
                    .child(self.header(index, header - top, p))
                    .child(
                        div()
                            .id(("native-diff-lines", index))
                            .role(Role::List)
                            .aria_label("Lines")
                            .absolute()
                            .left(INSET)
                            .right(INSET)
                            .top(px((below - top) as f32))
                            .bottom_0()
                            .a11y_synthetic_children(move |builder| {
                                for (key, node) in lines.into_iter().flatten() {
                                    builder.push_child(builder.synthetic_node_id(key), node);
                                }
                            }),
                    )
                    .child(
                        // The cards and the button are not above the header, which is before them.
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px((below - top) as f32))
                            .bottom_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(-below as f32))
                                    .children(here.into_iter().map(|(_, card)| card))
                                    .children(button.map(|(_, button)| button)),
                            ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    /// The visible lines of a file as text. VoiceOver reads nothing from drawn text by itself.
    fn describe(&self, index: usize, height: f64, scale: f64) -> Rows {
        let origin = self.bounds.origin.map(|value| f64::from(f32::from(value)));
        let file = &self.files[index];
        let node = |text: String, x: f64, y: f64, width: f64, height: f64| {
            let mut node = accesskit::Node::new(Role::Label);
            node.set_value(text);
            node.set_bounds(accesskit::Rect {
                x0: (origin.x + x) * scale,
                y0: (origin.y + y) * scale,
                x1: (origin.x + x + width) * scale,
                y1: (origin.y + y + height) * scale,
            });
            node
        };
        let mut lines = Rows::new();
        // The card itself is an AppKit view. Its name here gives its place between the lines.
        for (_, y, slot) in self
            .visible_slots(0., height)
            .filter(|slot| slot.0 == index)
        {
            let (left, width) = self.card_columns(index, slot.column);
            let name = self.cards.name(&slot.id);
            let card = node(name, left.into(), y, width.into(), LINE_HEIGHT.into());
            lines.push(((slot.id.clone(), 0), card));
        }
        let parts = self.visible_parts(0., height);
        for (_, body, area) in parts.filter(|part| part.0 == index) {
            let (diff, layout) = match &file.body {
                Body::Diff(diff, layout) => (diff, layout),
                Body::Message(text) => {
                    let inset = f64::from(f32::from(INSET));
                    let width = f64::from(f32::from(self.bounds.size.width)) - inset * 2.;
                    let text = node(text.to_string(), inset, body, width, MESSAGE);
                    lines.push(((file.path.clone(), 0), text));
                    continue;
                }
            };
            let columns = self.columns(diff, layout);
            let (top, bottom) = (area.start.max((HEADER - body) as f32), area.end);
            for band in layout.bands_in(top, bottom) {
                let (hunk, band) = (&diff.hunks[band], &layout.bands[band]);
                let y = body + f64::from(band.top) - SKIPPED;
                if hunk.skipped > 0 && y >= HEADER && band.top <= bottom {
                    let width = columns.x(columns.count - 1) + columns.width - columns.x(0);
                    let text = super::paint::skipped(hunk.skipped);
                    let text = node(text, columns.x(0).into(), y, width.into(), SKIPPED);
                    // The key of the first line, in a third column.
                    lines.push(((file.path.clone(), band.lines.start * 3 + 2), text));
                }
                for line in Layout::lines_in(band, top, bottom) {
                    let y = body + f64::from(layout.top(line));
                    for (column, row) in layout.cells(line).into_iter().enumerate() {
                        let Some(row) = row else { continue };
                        let number = layout.address(diff, line, column);
                        let number = number.map_or(0, |(_, number)| number);
                        let text = spoken(diff.rows[row], number, diff.line(diff.rows[row]));
                        let x = columns.x(column).into();
                        let text = node(text, x, y, columns.width.into(), LINE_HEIGHT.into());
                        lines.push(((file.path.clone(), line * 3 + column), text));
                    }
                }
            }
        }
        let top = |node: &accesskit::Node| node.bounds().map_or(0., |bounds| bounds.y0);
        lines.sort_by(|(_, a), (_, b)| top(a).total_cmp(&top(b)));
        lines
    }
}

/// The identity and the description of each visible line.
type Rows = Vec<((SharedString, usize), accesskit::Node)>;

fn spoken(row: Row, number: u32, text: &str) -> String {
    match row.kind {
        RowKind::Context => format!("{number}: {text}"),
        RowKind::Addition => format!("Added, {number}: {text}"),
        RowKind::Deletion => format!("Deleted, {number}: {text}"),
        RowKind::NoNewline => text.trim().to_owned(),
    }
}
