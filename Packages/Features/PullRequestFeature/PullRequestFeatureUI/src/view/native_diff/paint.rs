//! Draws the visible lines.
use super::{
    Body, HEADER, INSET, NativeDiff, Theme,
    columns::{Columns, advance},
    highlight::RowStyle,
    line::{Display, parts},
    styles::part_start,
    text::{Text, visible},
};
use crate::commands::commands;
use gh_design_system::{Palette, family};
use gpui::{
    App, Bounds, ContentMask, Context, Font, Hsla, Pixels, Point, Rgba, ShapedLine, SharedString,
    TextAlign, TextRun, Window, fill, font, point, px, size,
};
use pull_request_feature_core::native_diff::{FileDiff, LINE_HEIGHT, Layout, Row, RowKind};
use std::{ops::Range, time::SystemTime};

pub(super) const FONT_SIZE: Pixels = px(13.);
const LINE: Pixels = px(LINE_HEIGHT);

pub(super) fn shape(
    text: String,
    runs: &[(usize, Hsla)],
    face: &Font,
    window: &Window,
) -> ShapedLine {
    let runs: Vec<_> = runs
        .iter()
        .map(|(len, color)| TextRun {
            len: *len,
            font: face.clone(),
            color: *color,
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect();
    window
        .text_system()
        .shape_line(text.into(), FONT_SIZE, &runs, None)
}

fn draw(line: &ShapedLine, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let _ = line.paint(origin, LINE, TextAlign::Left, None, window, cx);
}

fn rectangle(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// The visible part of one file.
struct Area<'a> {
    path: &'a SharedString,
    diff: &'a FileDiff,
    layout: &'a Layout,
    theme: &'a Theme,
    columns: Columns,
    /// The selected lines, and the columns that show them.
    selected: Option<(Range<usize>, [bool; 2])>,
    text: Option<&'a Text>,
    text_color: Hsla,
    /// The position of the file body.
    origin: Point<f32>,
    left: f32,
    /// The visible range of the body.
    top: f32,
    bottom: f32,
}

impl NativeDiff {
    /// Starts background work for the lines in and near the view.
    pub(super) fn request_styles(&mut self, height: f64, cx: &mut Context<Self>) {
        let mut styles = std::mem::take(&mut self.styles);
        styles.begin_frame();
        for (index, _, lines) in self.visible_parts(-height, height * 2.) {
            let file = &self.files[index];
            let Body::Diff(diff, layout) = &file.body else {
                continue;
            };
            let lang = self.parsed[&file.path].lang;
            let (top, bottom) = (lines.start, lines.end);
            for hunk in layout.bands_in(top, bottom) {
                let lines = layout.lines_in(&layout.bands[hunk], top, bottom);
                let rows = lines.flat_map(|line| layout.cells(line)).flatten();
                styles.request((&file.path, lang), diff, hunk, rows, cx);
            }
        }
        styles.end_frame();
        self.styles = styles;
    }

    pub(super) fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let height = f64::from(bounds.size.height);
        self.resize(bounds, cx);
        self.scroll = self.scroll.min(self.height() - height).max(0.);
        self.request_styles(height, cx);
        let (mut lines, mut colors) = (false, false);
        let solid = (commands(cx).appearance)().1;
        let palette = Palette::for_window(window.appearance(), solid);
        let text_color = palette.accent.opacity(0.25).into();
        self.paint_slots(bounds, window);
        // The headers cover the code above this position.
        for (index, body, lines_in) in self.visible_parts(0., height) {
            let file = &self.files[index];
            let origin = point(
                f32::from(bounds.origin.x),
                (f64::from(bounds.origin.y) + body) as f32,
            );
            match &file.body {
                Body::Message(text) => {
                    let runs = [(text.len(), self.theme.number.into())];
                    let line = shape(text.to_string(), &runs, &font(family::sans()), window);
                    draw(
                        &line,
                        point(px(origin.x + 8.) + INSET, px(origin.y + 4.)),
                        window,
                        cx,
                    );
                }
                Body::Diff(diff, layout) => {
                    let selected = self.lines.as_ref();
                    let area = Area {
                        path: &file.path,
                        diff,
                        layout,
                        theme: &self.theme,
                        columns: self.columns(diff, layout),
                        selected: selected
                            .filter(|selected| selected.path == file.path)
                            .and_then(|selected| selected.drawn(diff, layout)),
                        text: self.text.as_ref().filter(|text| text.path == file.path),
                        text_color,
                        origin,
                        left: self.parsed[&file.path].left,
                        top: lines_in.start.max((HEADER - body) as f32),
                        bottom: lines_in.end,
                    };
                    lines = true;
                    colors |= self.paint_file(&area, window, cx);
                }
            }
        }
        if (lines && self.marks.line.is_none()) || (colors && self.marks.color.is_none()) {
            let view = cx.entity();
            window.on_next_frame(move |_, cx| {
                view.update(cx, |view, _| {
                    let now = SystemTime::now();
                    if lines {
                        view.marks.line.get_or_insert(now);
                    }
                    if colors {
                        view.marks.color.get_or_insert(now);
                    }
                });
            });
        }
    }

    /// Returns true if a visible line has syntax colours.
    fn paint_file(&self, area: &Area, window: &mut Window, cx: &mut App) -> bool {
        let face = font(family::monospace());
        let (diff, layout, columns) = (area.diff, area.layout, area.columns);
        let mut colored = false;
        for column in 0..columns.count {
            let base = rectangle(
                area.origin.x + columns.x(column),
                area.origin.y + area.top,
                columns.width,
                (area.bottom - area.top).max(0.),
            );
            window.paint_quad(fill(base, area.theme.base));
        }
        for index in layout.bands_in(area.top, area.bottom) {
            let (hunk, band) = (&diff.hunks[index], &layout.bands[index]);
            let lines = layout.lines_in(band, area.top, area.bottom);
            let y = |line: usize| area.origin.y + layout.top(line);
            for column in 0..columns.count {
                let cells: Vec<_> = lines
                    .clone()
                    .map(|line| Cell {
                        row: layout.cells(line)[column].map(|row| diff.rows[row]),
                        number: layout.address(diff, line, column).map(|(_, number)| number),
                        height: layout.line_height(line),
                        selected: area.selected.as_ref().is_some_and(|(lines, columns)| {
                            columns[column] && lines.contains(&line)
                        }),
                    })
                    .collect();
                let x = area.origin.x + columns.x(column);
                let mut start = lines.start;
                let block = |cell: &Cell| (cell.row.map(|row| row.kind), cell.selected);
                for cells in cells.chunk_by(|a, b| block(a) == block(b)) {
                    paint_block(area, cells, point(x, y(start)), window, cx);
                    start += cells.len();
                }
                let code = rectangle(
                    x + columns.gutter,
                    area.origin.y,
                    columns.width - columns.gutter,
                    layout.height,
                );
                window.with_content_mask(Some(ContentMask { bounds: code }), |window| {
                    for line in lines.clone() {
                        let Some(row) = layout.cells(line)[column] else {
                            continue;
                        };
                        let start = part_start(hunk.rows.start, row);
                        let style = self.styles.row(area.path, start, row);
                        colored |= style.is_some_and(|style| !style.spans.is_empty());
                        let text = area.text.filter(|text| text.column == column);
                        let length = diff.line(diff.rows[row]).len();
                        let selected = text.and_then(|text| text.in_line(line, length));
                        paint_code(
                            area,
                            row,
                            y(line),
                            layout.wrap(),
                            code,
                            (style, selected),
                            &face,
                            window,
                            cx,
                        );
                    }
                });
            }
        }
        colored
    }
}

/// One line in one column. The other column can have more lines.
struct Cell {
    row: Option<Row>,
    number: Option<u32>,
    selected: bool,
    height: f32,
}

/// Draws the backgrounds and the numbers of cells of one kind.
fn paint_block(area: &Area, cells: &[Cell], at: Point<f32>, window: &mut Window, cx: &mut App) {
    let (theme, columns, gutter) = (area.theme, area.columns, area.columns.gutter);
    let height = cells.iter().map(|cell| cell.height).sum();
    // A wrapped line can be much taller than the view.
    let seen = area.origin.y + area.top..area.origin.y + area.bottom;
    let Some(row) = cells[0].row else {
        let place = rectangle(at.x + gutter, at.y, columns.width - gutter, height);
        let hatch = gpui::pattern_slash(theme.hatch, 1.4, 6.6);
        window.paint_quad(fill(place, hatch));
        return;
    };
    let mut paint = |x: f32, width: f32, color: Rgba| {
        window.paint_quad(fill(rectangle(at.x + x, at.y, width, height), color));
    };
    let side = match row.kind {
        RowKind::Addition => Some(&theme.addition),
        RowKind::Deletion => Some(&theme.deletion),
        RowKind::Context | RowKind::NoNewline => None,
    };
    let shade = side.map_or(&theme.context, |side| &side.shade);
    let [line, number] = shade[usize::from(cells[0].selected)];
    if side.is_some() || cells[0].selected {
        paint(0., gutter - 2., number);
        paint(gutter, columns.width - gutter, line);
    }
    if row.kind == RowKind::Addition {
        paint(0., 4., theme.addition.mark);
    } else if row.kind == RowKind::Deletion {
        let first = ((seen.start - at.y) / 4.).max(0.) as usize;
        let end = ((seen.end - at.y).min(height) / 4.).max(0.) as usize;
        for stripe in first..end {
            let y = at.y + stripe as f32 * 4.;
            window.paint_quad(fill(rectangle(at.x, y, 4., 2.), theme.deletion.mark));
        }
    }
    let color = match cells[0].selected {
        true => theme.selected_number,
        false => side.map_or(theme.number, |side| side.mark),
    };
    let mut top = at.y;
    for cell in cells {
        let y = top;
        top += cell.height;
        let Some(number) = cell.number else { continue };
        let text = number.to_string();
        let x = at.x + gutter - 2. - (text.len() + 1) as f32 * advance();
        let runs = [(text.len(), color.into())];
        let line = shape(text, &runs, &font(family::monospace()), window);
        draw(&line, point(px(x), px(y)), window, cx);
    }
}

#[expect(clippy::too_many_arguments, reason = "one call for each drawn line")]
fn paint_code(
    area: &Area,
    row: usize,
    y: f32,
    wrap: Option<usize>,
    code: Bounds<Pixels>,
    (style, selected): (Option<&RowStyle>, Option<(Range<usize>, bool)>),
    face: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    let diff = area.diff;
    let row = diff.rows[row];
    let source = diff.line(row);
    if source.is_empty() && selected.is_none() {
        return;
    }
    // The drawn parts of the line: the whole line, or its visual lines.
    let parts = match wrap {
        None => vec![(
            0..source.len(),
            Display::new(source, visible(&area.columns, area.left)),
        )],
        Some(width) => parts(source, width),
    };
    let count = parts.len();
    for (index, (bytes, display)) in parts.into_iter().enumerate() {
        let y = y + index as f32 * LINE_HEIGHT;
        let seen = area.origin.y + area.top - LINE_HEIGHT..area.origin.y + area.bottom;
        if count > 1 && !seen.contains(&y) {
            continue;
        }
        // The line break is after the last part.
        let selected = selected.as_ref().and_then(|(range, more)| {
            let (from, to) = (range.start.max(bytes.start), range.end.min(bytes.end));
            let more = *more && index + 1 == count;
            (from < to || more && from <= to)
                .then(|| (display.position(from)..display.position(to), more))
        });
        let at = point(
            f32::from(code.origin.x) + advance() - area.left + display.column as f32 * advance(),
            y,
        );
        paint_part(area, row, display, (style, selected), at, face, window, cx);
    }
}

/// Draws one visual line with its backgrounds.
#[expect(clippy::too_many_arguments, reason = "one call for each drawn part")]
fn paint_part(
    area: &Area,
    row: Row,
    display: Display,
    (style, selected): (Option<&RowStyle>, Option<(Range<usize>, bool)>),
    Point { x, y }: Point<f32>,
    face: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    let theme = area.theme;
    let mut runs: Vec<(usize, Hsla)> = Vec::new();
    let mut end = 0;
    for span in style.iter().flat_map(|style| &style.spans) {
        let from = display.position(span.start.into()).max(end);
        let to = display.position(span.end.into());
        if from > end {
            runs.push((from - end, theme.text));
        }
        if to > from {
            runs.push((to - from, theme.token(span.token)));
            end = to;
        }
    }
    let plain = if row.kind == RowKind::NoNewline {
        theme.text.opacity(0.6)
    } else {
        theme.text
    };
    runs.push((display.text.len() - end, plain));
    let words = style.map_or(&[][..], |style| &style.words);
    let word = if row.kind == RowKind::Deletion {
        theme.deletion.word
    } else {
        theme.addition.word
    };
    let text: Vec<_> = words
        .iter()
        .map(|range| display.position(range.start)..display.position(range.end))
        .filter(|range| !range.is_empty())
        .collect();
    let line = shape(display.text, &runs, face, window);
    for range in text {
        let from = f32::from(line.x_for_index(range.start));
        let to = f32::from(line.x_for_index(range.end));
        let quad = rectangle(x + from, y, to - from, LINE_HEIGHT);
        window.paint_quad(fill(quad, word).corner_radii(px(3.)));
    }
    if let Some((range, more)) = selected {
        let from = f32::from(line.x_for_index(range.start));
        // A short part after the text shows that the line break is in the selection.
        let end = if more { advance() / 2. } else { 0. };
        let to = f32::from(line.x_for_index(range.end)) + end;
        let quad = rectangle(x + from, y, to - from, LINE_HEIGHT);
        window.paint_quad(fill(quad, area.text_color));
    }
    draw(&line, point(px(x), px(y)), window, cx);
}
