//! Draws the rows of a field of more than one line.

use super::{TextField, area_layout::Rows, element::drag_listeners};
use crate::Palette;
use gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Style, TextAlign, TextRun, UnderlineStyle, Window, fill,
    point, px, relative, size,
};

pub(super) struct Text(pub Entity<TextField>);

impl Element for Text {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    /// Wraps the text for this width, and scrolls to the caret after a change.
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let p = Palette::for_window(window.appearance(), true);
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let height = window.line_height();
        let field = self.0.read(cx);
        let text = field.editor.text();
        let marked = field.editor.marked().unwrap_or(0..0);
        let run = |len, underline| TextRun {
            len,
            font: style.font(),
            color: style.color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let line = UnderlineStyle {
            color: Some(style.color),
            thickness: px(1.),
            wavy: false,
        };
        let runs: Vec<_> = [
            run(marked.start, None),
            run(marked.len(), Some(line)),
            run(text.len() - marked.end, None),
        ]
        .into_iter()
        .filter(|run| run.len > 0)
        .collect();
        // Room for the caret after the last character of a row.
        let width = (bounds.size.width - px(1.)).max(px(1.));
        // ponytail: a change shapes its whole line again. A line of 256 KB
        // takes 0.4 to 1.7 s for each key, and GitHub refuses a comment above
        // 65,536 characters. Shape long lines in chunks if that stalls.
        // Shaping can only fail when a font cannot be loaded.
        let shaped = window
            .text_system()
            .shape_text(text.to_owned().into(), font_size, &runs, Some(width), None)
            .unwrap_or_default();
        let mut rows = Rows::new(shaped.into_vec());
        if text.is_empty() {
            let mut hint = run(field.placeholder.len(), None);
            hint.color = p.secondary.into();
            rows.placeholder = Some(window.text_system().shape_line(
                field.placeholder.clone(),
                font_size,
                &[hint],
                None,
            ));
        }
        let head = field.editor.head();
        self.0.update(cx, |field, _| {
            let Some(area) = &mut field.area else { return };
            let caret = rows.position(head, area.upstream, height).y;
            let all = height * rows.rows.len() as f32;
            let mut scroll = field.scroll;
            let resized = area.bounds.size != bounds.size;
            if std::mem::take(&mut area.follow) || resized {
                scroll = scroll.min(caret).max(caret + height - bounds.size.height);
            }
            field.scroll = scroll
                .min((all - bounds.size.height).max(px(0.)))
                .max(px(0.));
            (area.rows, area.bounds, area.height) = (rows, bounds, height);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let field = self.0.read(cx);
        let focus = field.focus.clone();
        let enabled = field.enabled;
        if enabled {
            let handler = ElementInputHandler::new(bounds, self.0.clone());
            window.handle_input(&focus, handler, cx);
        }
        let p = Palette::for_window(window.appearance(), true);
        let focused = focus.is_focused(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let field = self.0.read(cx);
            let Some(area) = &field.area else { return };
            let (rows, height, scroll) = (&area.rows, area.height, field.scroll);
            let selection = field.editor.selection();
            let top = bounds.top() - scroll;
            let first = (scroll / height) as usize;
            let shown = first..first + (bounds.size.height / height) as usize + 2;
            for (row, from, to) in rows.selected(selection.clone(), shown.clone()) {
                let y = top + height * row as f32;
                let area = Bounds::from_corners(
                    point(bounds.left() + from, y),
                    point(bounds.left() + to, y + height),
                );
                window.paint_quad(fill(area, p.accent.opacity(0.25)));
            }
            let caret = (focused && enabled && selection.is_empty()).then(|| {
                let at = rows.position(field.editor.head(), area.upstream, height);
                let origin = point(bounds.left() + at.x, top + at.y);
                Bounds::new(origin, size(px(1.), height))
            });
            // Only the lines that have a row in the view.
            let lines = rows.lines.clone();
            let start = rows.first.partition_point(|&row| row <= first).max(1) - 1;
            let visible: Vec<_> = rows.first[start..]
                .iter()
                .enumerate()
                .take_while(|&(_, &row)| row < shown.end)
                .map(|(at, &row)| (start + at, row))
                .collect();
            let placeholder = rows.placeholder.clone();
            if let Some(line) = placeholder {
                // A shaped line can only fail to paint when a glyph cannot be drawn.
                line.paint(bounds.origin, height, TextAlign::Left, None, window, cx)
                    .ok();
            } else {
                for (line, row) in visible {
                    let origin = point(bounds.left(), top + height * row as f32);
                    lines[line]
                        .paint(origin, height, TextAlign::Left, None, window, cx)
                        .ok();
                }
            }
            if let Some(caret) = caret {
                window.paint_quad(fill(caret, p.foreground));
            }
        });
        drag_listeners(&self.0, window);
    }
}
