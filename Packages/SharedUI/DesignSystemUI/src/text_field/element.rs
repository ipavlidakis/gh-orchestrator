//! Draws the line of a field, and connects it to the input methods.

use super::{TextField, editor::to_utf16};
use crate::Palette;
use gpui::{
    App, Bounds, ContentMask, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, ShapedLine,
    Style, TextAlign, TextRun, UnderlineStyle, Window, fill, point, px, relative, size,
};

pub(super) struct Line(pub Entity<TextField>);

pub(super) struct Prepared {
    line: ShapedLine,
    scroll: Pixels,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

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
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let field = self.0.read(cx);
        let p = Palette::for_window(window.appearance(), true);
        let style = window.text_style();
        let text = field.editor.text();
        let (shown, color) = if text.is_empty() {
            (field.placeholder.clone(), p.secondary.into())
        } else {
            (text.to_owned().into(), style.color)
        };
        let run = |len, underline| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let runs: Vec<_> = match field.editor.marked() {
            Some(marked) => {
                let line = UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                };
                [
                    run(marked.start, None),
                    run(marked.len(), Some(line)),
                    run(shown.len() - marked.end, None),
                ]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
            }
            None => vec![run(shown.len(), None)],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(shown, font_size, &runs, None);
        // Scrolls as far as it must to show the caret, and no further than the end.
        let (caret, width) = if text.is_empty() {
            (px(0.), px(0.))
        } else {
            (line.x_for_index(field.editor.head()), line.width)
        };
        let room = (bounds.size.width - px(1.)).max(px(0.));
        let scroll = field
            .scroll
            .min(caret)
            .max(caret - room)
            .min((width - room).max(px(0.)))
            .max(px(0.));
        Prepared { line, scroll }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let field = self.0.read(cx);
        let (focus, enabled) = (field.focus.clone(), field.enabled);
        let (selection, head) = (field.editor.selection(), field.editor.head());
        let empty = field.editor.text().is_empty();
        let p = Palette::for_window(window.appearance(), true);
        if enabled {
            let handler = ElementInputHandler::new(bounds, self.0.clone());
            window.handle_input(&focus, handler, cx);
        }
        let line = &prepared.line;
        let left = bounds.left() - prepared.scroll;
        let at = |index| {
            if empty {
                left
            } else {
                left + line.x_for_index(index)
            }
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let focused = focus.is_focused(window);
            if !selection.is_empty() {
                let area = Bounds::from_corners(
                    point(at(selection.start), bounds.top()),
                    point(at(selection.end), bounds.bottom()),
                );
                window.paint_quad(fill(area, p.accent.opacity(0.25)));
            }
            let origin = point(left, bounds.top());
            let height = window.line_height();
            // A shaped line can only fail to paint when a glyph cannot be drawn.
            line.paint(origin, height, TextAlign::Left, None, window, cx)
                .ok();
            if focused && enabled && selection.is_empty() {
                let caret = Bounds::new(
                    point(at(head), bounds.top()),
                    size(px(1.), bounds.size.height),
                );
                window.paint_quad(fill(caret, p.foreground));
            }
        });
        drag_listeners(&self.0, window);
        let line = prepared.line.clone();
        let scroll = prepared.scroll;
        self.0.update(cx, |field, _| {
            field.scroll = scroll;
            field.layout = Some((line, bounds));
        });
    }
}

/// A drag goes on outside the field. Both listeners exist on every frame,
/// because a press and release can come between two frames.
pub(super) fn drag_listeners(field: &Entity<TextField>, window: &mut Window) {
    let entity = field.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.bubble() && entity.read(cx).selecting {
            let held = event.pressed_button == Some(MouseButton::Left);
            let position = event.position;
            entity.update(cx, |field, cx| {
                if held {
                    field.drag(position, window, cx);
                } else {
                    field.selecting = false;
                }
            });
        }
    });
    let entity = field.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase.bubble() && event.button == MouseButton::Left {
            entity.update(cx, |field, _| field.selecting = false);
        }
    });
}

impl TextField {
    /// The caret position closest to a point of the window.
    pub(super) fn index_at(&self, position: gpui::Point<Pixels>) -> usize {
        if self.area.is_some() {
            return self.hit(position).0;
        }
        match &self.layout {
            Some((line, bounds)) if !self.editor.text().is_empty() => {
                line.closest_index_for_x(position.x - bounds.left() + self.scroll)
            }
            _ => 0,
        }
    }

    /// Where a UTF-16 range is drawn, for the window of an input method.
    pub(super) fn bounds_of(
        &self,
        range: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
    ) -> Option<Bounds<Pixels>> {
        if self.area.is_some() {
            return self.area_bounds_of(range, bounds);
        }
        let (line, _) = self.layout.as_ref()?;
        let text = self.editor.text();
        let x = |units| {
            let index = super::editor::from_utf16(text, units);
            let offset = if text.is_empty() {
                px(0.)
            } else {
                line.x_for_index(index)
            };
            bounds.left() + offset - self.scroll
        };
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    pub(super) fn units_at(&self, position: gpui::Point<Pixels>) -> usize {
        to_utf16(self.editor.text(), self.index_at(position))
    }
}
