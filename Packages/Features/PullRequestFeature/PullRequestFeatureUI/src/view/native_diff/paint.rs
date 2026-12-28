//! Draws the visible lines, and describes them to assistive technology.
use super::{Body, HEADER, INSET, NativeDiff, Theme, line::Display, styles::part_start};
use gpui::{
    App, Bounds, ContentMask, Context, Element, ElementId, Entity, Font, GlobalElementId, Hsla,
    InspectorElementId, LayoutId, Pixels, Point, Rgba, Role, ShapedLine, SharedString, Style,
    TextAlign, TextRun, Window, accesskit, fill, font, point, px, relative, size,
};
use pull_request_feature_core::native_diff::{
    FileDiff, GAP, LINE_HEIGHT, Row, RowKind, SEPARATOR_HEIGHT,
};
use std::time::SystemTime;

const FONT: &str = ".AppleSystemUIFontMonospaced";
const FONT_SIZE: Pixels = px(13.);
/// The advance of one SF Mono column at the font size.
const COLUMN: f32 = 8.036_133;
const LINE: Pixels = px(LINE_HEIGHT);

fn gutter_width(diff: &FileDiff) -> f32 {
    let digits = diff.largest_number.max(1).ilog10() + 1;
    (digits + 3) as f32 * COLUMN + 2.
}

/// The width that shows the widest line of a file, with the insets of the view.
pub(super) fn code_width(diff: &FileDiff) -> f32 {
    gutter_width(diff) + (diff.columns + 2) as f32 * COLUMN + 2. * f32::from(INSET)
}

fn shape(text: String, runs: &[(usize, Hsla)], face: &Font, window: &Window) -> ShapedLine {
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
    theme: &'a Theme,
    /// The position of the file body and the width of its rows.
    origin: Point<f32>,
    width: f32,
    left: f32,
    /// The visible range of the body.
    top: f32,
    bottom: f32,
}

impl NativeDiff {
    /// Calls the action for each file body in the view, with the visible range of that body.
    fn visible_bodies(&self, height: f64) -> impl Iterator<Item = (usize, f64)> {
        let first = self.file_at(self.scroll).unwrap_or(self.files.len());
        (first..self.files.len())
            .map(|index| (index, self.tops[index] + HEADER - self.scroll))
            .take_while(move |(_, top)| *top < height)
            .filter(|(index, _)| !self.files[*index].collapsed)
    }

    /// Starts background work for the lines in and near the view.
    fn request_styles(&mut self, height: f64, cx: &mut Context<Self>) {
        let mut styles = std::mem::take(&mut self.styles);
        styles.begin_frame();
        for (index, body) in self.visible_bodies(height * 2.) {
            let file = &self.files[index];
            let Body::Diff(diff) = &file.body else {
                continue;
            };
            let lang = self.parsed[&file.path].lang;
            let (top, bottom) = ((-height - body) as f32, (height * 2. - body) as f32);
            for hunk in diff.hunks_in(top, bottom) {
                let rows = diff.rows_in(&diff.hunks[hunk], top, bottom);
                styles.request((&file.path, lang), diff, hunk, rows, cx);
            }
        }
        styles.end_frame();
        self.styles = styles;
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let height = f64::from(bounds.size.height);
        self.bounds = bounds;
        self.scroll = self.scroll.min(self.height() - height).max(0.);
        self.request_styles(height, cx);
        let (mut lines, mut colors) = (false, false);
        for (index, body) in self.visible_bodies(height) {
            let file = &self.files[index];
            let origin = point(
                f32::from(bounds.origin.x + INSET),
                (f64::from(bounds.origin.y) + body) as f32,
            );
            let width = f32::from(bounds.size.width - INSET * 2.);
            match &file.body {
                Body::Message(text) => {
                    let runs = [(text.len(), self.theme.number.into())];
                    let line = shape(text.to_string(), &runs, &font(".SystemUIFont"), window);
                    draw(
                        &line,
                        point(px(origin.x + 8.), px(origin.y + 4.)),
                        window,
                        cx,
                    );
                }
                Body::Diff(diff) => {
                    let area = Area {
                        path: &file.path,
                        diff,
                        theme: &self.theme,
                        origin,
                        width,
                        left: self.parsed[&file.path].left,
                        // The header covers the code above this position.
                        top: (if body < HEADER { HEADER } else { 0. } - body).max(0.) as f32,
                        bottom: (height - body) as f32,
                    };
                    lines = true;
                    colors |= self.paint_file(&area, window, cx);
                }
            }
        }
        self.paint_indicator(bounds, window);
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
        let face = font(FONT);
        let (diff, theme) = (area.diff, area.theme);
        let gutter = gutter_width(diff);
        let mut colored = false;
        let end = area.bottom.min(diff.height);
        let base = rectangle(
            area.origin.x,
            area.origin.y + area.top,
            area.width,
            (end - area.top).max(0.),
        );
        window.paint_quad(fill(base, theme.base));
        for index in diff.hunks_in(area.top, area.bottom) {
            let hunk = &diff.hunks[index];
            if hunk.skipped > 0 {
                let y = area.origin.y + hunk.top - GAP - SEPARATOR_HEIGHT;
                let bar = rectangle(area.origin.x + 8., y, area.width - 16., SEPARATOR_HEIGHT);
                window.paint_quad(fill(bar, theme.separator).corner_radii(px(6.)));
                let lines = if hunk.skipped == 1 { "line" } else { "lines" };
                let text = format!("{} unmodified {lines}", hunk.skipped);
                let runs = [(text.len(), theme.number.into())];
                let line = shape(text, &runs, &font(".SystemUIFont"), window);
                draw(
                    &line,
                    point(px(area.origin.x + 16.), px(y + 6.)),
                    window,
                    cx,
                );
            }
            let rows = diff.rows_in(hunk, area.top, area.bottom);
            let y = |row: usize| {
                area.origin.y + hunk.top + (row - hunk.rows.start) as f32 * LINE_HEIGHT
            };
            let mut start = rows.start;
            for block in diff.rows[rows.clone()].chunk_by(|a, b| a.kind == b.kind) {
                paint_block(area, block, y(start), gutter, window, cx);
                start += block.len();
            }
            let code = rectangle(
                area.origin.x + gutter,
                area.origin.y,
                area.width - gutter,
                diff.height,
            );
            window.with_content_mask(Some(ContentMask { bounds: code }), |window| {
                for row in rows {
                    let start = part_start(hunk.rows.start, row);
                    let style = self.styles.row(area.path, start, row);
                    colored |= style.is_some_and(|style| !style.spans.is_empty());
                    paint_code(area, row, y(row), code, style, &face, window, cx);
                }
            });
        }
        colored
    }

    /// ponytail: this shows the position only. A real view needs a scroller that can be dragged.
    fn paint_indicator(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let (view, all) = (f64::from(bounds.size.height), self.height());
        if all <= view {
            return;
        }
        let track = view - 6.;
        let height = (track * view / all).max(20.);
        let top = 3. + (track - height) * self.scroll / (all - view);
        let thumb = rectangle(
            f32::from(bounds.right()) - 8.,
            f32::from(bounds.origin.y) + top as f32,
            5.,
            height as f32,
        );
        window.paint_quad(fill(thumb, self.theme.number.opacity(0.6)).corner_radii(px(3.)));
    }

    /// The visible lines as text. VoiceOver reads nothing from drawn text by itself.
    fn describe(&self, bounds: Bounds<Pixels>, scale: f64) -> Lines {
        let height = f64::from(bounds.size.height);
        let mut lines = Lines::new();
        for (index, body) in self.visible_bodies(height) {
            let file = &self.files[index];
            let Body::Diff(diff) = &file.body else {
                continue;
            };
            let (top, bottom) = ((HEADER - body).max(0.) as f32, (height - body) as f32);
            for hunk in &diff.hunks[diff.hunks_in(top, bottom)] {
                for row in diff.rows_in(hunk, top, bottom) {
                    let line = diff.rows[row];
                    let mut node = accesskit::Node::new(Role::Label);
                    node.set_value(spoken(line, diff.line(line)));
                    let y = f64::from(bounds.origin.y)
                        + body
                        + f64::from(hunk.top)
                        + (row - hunk.rows.start) as f64 * f64::from(LINE_HEIGHT);
                    node.set_bounds(accesskit::Rect {
                        x0: f64::from(bounds.origin.x) * scale,
                        y0: y * scale,
                        x1: f64::from(bounds.right()) * scale,
                        y1: (y + f64::from(LINE_HEIGHT)) * scale,
                    });
                    lines.push(((file.path.clone(), row), node));
                }
            }
        }
        lines
    }
}

/// The identity and the description of each visible line.
type Lines = Vec<((SharedString, usize), accesskit::Node)>;

fn spoken(row: Row, text: &str) -> String {
    match row.kind {
        RowKind::Context => format!("{}: {text}", row.number),
        RowKind::Addition => format!("Added, {}: {text}", row.number),
        RowKind::Deletion => format!("Deleted, {}: {text}", row.number),
        RowKind::NoNewline => text.trim().to_owned(),
    }
}

/// Draws the backgrounds and the numbers of rows of one kind.
fn paint_block(area: &Area, rows: &[Row], y: f32, gutter: f32, window: &mut Window, cx: &mut App) {
    let theme = area.theme;
    let height = rows.len() as f32 * LINE_HEIGHT;
    let mut paint = |x: f32, width: f32, color: Rgba| {
        window.paint_quad(fill(rectangle(area.origin.x + x, y, width, height), color));
    };
    let side = match rows[0].kind {
        RowKind::Addition => Some(&theme.addition),
        RowKind::Deletion => Some(&theme.deletion),
        RowKind::Context | RowKind::NoNewline => None,
    };
    if let Some(side) = side {
        paint(0., gutter - 2., side.gutter);
        paint(gutter - 2., 2., theme.base);
        paint(gutter, area.width - gutter, side.line);
        if rows[0].kind == RowKind::Addition {
            paint(0., 4., side.mark);
        } else {
            for stripe in 0..(height / 4.) as usize {
                let y = y + stripe as f32 * 4.;
                window.paint_quad(fill(rectangle(area.origin.x, y, 4., 2.), side.mark));
            }
        }
    }
    let color = side.map_or(theme.number, |side| side.mark);
    for (index, row) in rows.iter().enumerate() {
        if row.kind == RowKind::NoNewline {
            continue;
        }
        let text = row.number.to_string();
        let x = area.origin.x + gutter - 2. - (text.len() + 1) as f32 * COLUMN;
        let line = shape(
            text.clone(),
            &[(text.len(), color.into())],
            &font(FONT),
            window,
        );
        let y = y + index as f32 * LINE_HEIGHT;
        draw(&line, point(px(x), px(y)), window, cx);
    }
}

#[expect(clippy::too_many_arguments, reason = "one call for each drawn line")]
fn paint_code(
    area: &Area,
    row: usize,
    y: f32,
    code: Bounds<Pixels>,
    style: Option<&super::highlight::RowStyle>,
    face: &Font,
    window: &mut Window,
    cx: &mut App,
) {
    let (diff, theme) = (area.diff, area.theme);
    let row = diff.rows[row];
    let source = diff.line(row);
    if source.is_empty() {
        return;
    }
    let first = (area.left / COLUMN) as usize;
    let count = (f32::from(code.size.width) / COLUMN) as usize + 2;
    let display = Display::new(source, first..first + count);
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
    let x = f32::from(code.origin.x) + COLUMN - area.left + display.column as f32 * COLUMN;
    let words = style.map_or(&[][..], |style| &style.words);
    let word = if row.kind == RowKind::Deletion {
        theme.deletion.word
    } else {
        theme.addition.word
    };
    let text: Vec<_> = words
        .iter()
        .map(|range| display.position(range.start)..display.position(range.end))
        .collect();
    let line = shape(display.text, &runs, face, window);
    for range in text {
        let from = f32::from(line.x_for_index(range.start));
        let to = f32::from(line.x_for_index(range.end));
        let quad = rectangle(x + from, y, to - from, LINE_HEIGHT);
        window.paint_quad(fill(quad, word).corner_radii(px(3.)));
    }
    draw(&line, point(px(x), px(y)), window, cx);
}

/// The element that draws the code. A canvas cannot add nodes to the accessibility tree.
pub(super) struct Code(pub Entity<NativeDiff>);

impl Element for Code {
    type RequestLayoutState = ();
    type PrepaintState = Lines;

    fn id(&self) -> Option<ElementId> {
        Some("native-diff-code".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(Role::Document)
    }

    fn a11y_synthetic_children(
        &mut self,
        lines: &mut Lines,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        for (key, node) in lines.drain(..) {
            builder.push_child(builder.synthetic_node_id(key), node);
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Lines {
        if window.is_a11y_active() {
            let scale = f64::from(window.scale_factor());
            self.0.read(cx).describe(bounds, scale)
        } else {
            Lines::new()
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        _: &mut Lines,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.update(cx, |view, cx| view.paint(bounds, window, cx));
    }
}
