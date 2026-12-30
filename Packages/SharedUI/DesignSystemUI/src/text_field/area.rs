//! What a field of more than one line adds: its keys, the movement between
//! drawn rows, and the view.

use super::{
    CONTEXT, End, Home, SelectEnd, SelectHome, TextField, area_element::Text, area_layout::Rows,
    editor::Motion,
};
use crate::{BackTab, Palette, Tab, TextFieldModel, radius};
use gpui::{
    App, Context, CursorStyle, Div, KeyBinding, MouseButton, Pixels, Point, Role, ScrollEvent,
    Stateful, Window, div, prelude::*, px,
};
use std::rc::Rc;

gpui::actions!(
    gh_text_area,
    [
        Up,
        Down,
        SelectUp,
        SelectDown,
        PageUp,
        PageDown,
        SelectPageUp,
        SelectPageDown,
        TextStart,
        TextEnd,
        SelectTextStart,
        SelectTextEnd,
        NewLine,
        Submit
    ]
);

const AREA: &str = "GhTextArea";

/// Command+Enter on macOS, Ctrl+Enter elsewhere.
pub(super) const SUBMIT: &str = if cfg!(target_os = "macos") {
    "cmd-enter"
} else {
    "ctrl-enter"
};

pub(super) fn bind_keys(cx: &mut App) {
    let context = Some(AREA);
    macro_rules! bind {
        ($($key:expr => $action:ident),+ $(,)?) => {
            cx.bind_keys([$(KeyBinding::new($key, $action, context)),+])
        };
    }
    bind!(
        "up" => Up, "down" => Down, "shift-up" => SelectUp, "shift-down" => SelectDown,
        "pageup" => PageUp, "pagedown" => PageDown,
        "shift-pageup" => SelectPageUp, "shift-pagedown" => SelectPageDown,
        "ctrl-home" => TextStart, "ctrl-end" => TextEnd,
        "ctrl-shift-home" => SelectTextStart, "ctrl-shift-end" => SelectTextEnd,
        "enter" => NewLine, "shift-enter" => NewLine, SUBMIT => Submit,
        "tab" => Tab, "shift-tab" => BackTab,
    );
}

pub(super) struct Area {
    submitted: Rc<dyn Fn(String)>,
    pub rows: Rows,
    /// The bounds of the text, and the height of one row, of the last frame.
    pub bounds: gpui::Bounds<Pixels>,
    pub height: Pixels,
    /// The next frame must show the caret.
    pub follow: bool,
    /// The caret ends a wrapped row and does not start the next one.
    pub upstream: bool,
    /// The column that Up and Down keep.
    goal: Option<Pixels>,
}

impl TextField {
    /// A field of more than one line. It fills the space that it gets, wraps and
    /// scrolls. Enter starts a new line, and Ctrl+Enter (Command+Enter on macOS) gives the value to
    /// `submitted`, which runs as `edited` does.
    pub fn area(
        model: &TextFieldModel,
        edited: Box<dyn Fn(String)>,
        submitted: Box<dyn Fn(String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = Self::new(model, edited, cx);
        field.editor = super::editor::Editor::multiline();
        field.editor.set_value(&model.value);
        field.reported = field.editor.text().to_owned();
        field.area = Some(Area {
            submitted: submitted.into(),
            rows: Rows::default(),
            bounds: Default::default(),
            height: px(0.),
            follow: true,
            upstream: false,
            goal: None,
        });
        field
    }

    /// Ends what only holds from one movement to the next.
    pub(super) fn settle(&mut self) {
        if let Some(area) = &mut self.area {
            (area.goal, area.upstream) = (None, false);
        }
    }

    pub(super) fn follow(&mut self) {
        if let Some(area) = &mut self.area {
            area.follow = true;
        }
    }

    pub(super) fn set_upstream(&mut self, upstream: bool) {
        if let Some(area) = &mut self.area {
            area.upstream = upstream;
        }
    }

    /// The position closest to a point of the window, and whether it ends a
    /// wrapped row.
    pub(super) fn hit(&self, position: Point<Pixels>) -> (usize, bool) {
        let Some(area) = &self.area else {
            return (self.index_at(position), false);
        };
        if self.editor.text().is_empty() || area.height <= px(0.) {
            return (0, false);
        }
        let y = position.y - area.bounds.top() + self.scroll;
        let row = ((y / area.height).max(0.) as usize).min(area.rows.rows.len().saturating_sub(1));
        area.rows.index_in(row, position.x - area.bounds.left())
    }

    /// The line around a position, which a third click selects. A field of one
    /// line selects all of its text.
    pub(super) fn select_paragraph(&mut self, index: usize) {
        let text = self.editor.text();
        // The rows of the last frame can be of a longer text.
        let index = text.floor_char_boundary(index);
        let start = text[..index].rfind('\n').map_or(0, |at| at + 1);
        let end = text[index..].find('\n').map_or(text.len(), |at| index + at);
        self.editor.select(start..end);
    }

    pub(super) fn area_bounds_of(
        &self,
        range: std::ops::Range<usize>,
        bounds: gpui::Bounds<Pixels>,
    ) -> Option<gpui::Bounds<Pixels>> {
        let area = self.area.as_ref()?;
        let text = self.editor.text();
        let start = super::editor::from_utf16(text, range.start);
        let end = super::editor::from_utf16(text, range.end);
        let mut at = area.rows.position(start, false, area.height);
        let row = (at.y / area.height.max(px(1.))) as usize;
        let right = if area.rows.rows.is_empty() {
            at.x
        } else {
            area.rows.x(row, end)
        };
        at.y -= self.scroll;
        let origin = bounds.origin + at;
        Some(gpui::Bounds::from_corners(
            origin,
            gpui::point(bounds.left() + right, origin.y + area.height),
        ))
    }

    /// Moves `rows` drawn rows. Past the first or the last row, the caret goes
    /// to that end of the text.
    fn vertical(&mut self, rows: isize, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.area else { return };
        if !self.enabled || area.rows.rows.is_empty() {
            return;
        }
        let row = area.rows.row(self.editor.head(), area.upstream);
        let goal = area
            .goal
            .unwrap_or_else(|| area.rows.x(row, self.editor.head()));
        let target = row as isize + rows;
        let (index, upstream) = if target < 0 {
            (0, false)
        } else if target as usize >= area.rows.rows.len() {
            (self.editor.text().len(), false)
        } else {
            area.rows.index_in(target as usize, goal)
        };
        self.editor.move_to(index, extend);
        if let Some(area) = &mut self.area {
            (area.goal, area.upstream) = (Some(goal), upstream);
        }
        self.changed(window, cx);
    }

    fn page(&self) -> isize {
        self.area.as_ref().map_or(1, |area| {
            let rows = area.bounds.size.height / area.height.max(px(1.));
            (rows as isize - 1).max(1)
        })
    }

    /// Home and End stay on the drawn row.
    fn row_edge(&mut self, end: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.area else { return };
        if !self.enabled || area.rows.rows.is_empty() {
            return;
        }
        let row = area.rows.row(self.editor.head(), area.upstream);
        let found = &area.rows.rows[row];
        let index = if end { found.end } else { found.start };
        let upstream = end && area.rows.wraps(row);
        self.settle();
        self.editor.move_to(index, extend);
        self.set_upstream(upstream);
        self.changed(window, cx);
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.area else { return };
        // A composed text is not a value yet.
        if self.enabled && self.editor.marked().is_none() {
            let (submitted, value) = (area.submitted.clone(), self.editor.text().to_owned());
            cx.spawn(async move |_, _| submitted(value)).detach();
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(area) = &self.area else { return };
        let all = area.height * area.rows.rows.len() as f32;
        let most = (all - area.bounds.size.height).max(px(0.));
        let scroll = (self.scroll - event.delta.pixel_delta(window.line_height()).y)
            .max(px(0.))
            .min(most);
        // At either end, the view around the field scrolls instead.
        if scroll != self.scroll {
            self.scroll = scroll;
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn render_area(
        &mut self,
        focused: bool,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        macro_rules! vertical {
            ($field:ident, $action:ty, $rows:expr, $extend:literal) => {
                $field.on_action(cx.listener(|field, _: &$action, window, cx| {
                    let rows = $rows(&*field);
                    field.vertical(rows, $extend, window, cx)
                }))
            };
        }
        macro_rules! edge {
            ($field:ident, $action:ty, $end:literal, $extend:literal) => {
                $field.on_action(cx.listener(|field, _: &$action, window, cx| {
                    field.row_edge($end, $extend, window, cx)
                }))
            };
        }
        macro_rules! on {
            ($field:ident, $action:ty, $edit:expr) => {
                $field.on_action(
                    cx.listener(|field, _: &$action, window, cx| field.edit(window, cx, $edit)),
                )
            };
        }
        let field = div()
            .id("gh-text-area")
            .key_context(format!("{CONTEXT} {AREA}").as_str())
            .track_focus(&self.focus)
            .role(Role::MultilineTextInput)
            .aria_label(self.label.clone())
            .aria_value(self.editor.text().to_owned())
            .aria_placeholder(self.placeholder.clone())
            .size_full()
            .px(px(8.))
            .py(px(4.))
            .rounded(px(radius::CONTROL))
            .border_2()
            .border_color(if focused { p.accent } else { p.border })
            .bg(p.content)
            .text_color(if self.enabled {
                p.foreground
            } else {
                p.secondary
            })
            .when(self.enabled, |field| field.cursor(CursorStyle::IBeam))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_scroll(cx.listener(Self::wheel))
            .on_action(cx.listener(Self::submit))
            .on_action(cx.listener(|_, _: &Tab, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &BackTab, window, cx| window.focus_prev(cx)));
        let field = self.editing_actions(field, cx);
        let field = vertical!(field, Up, |_: &TextField| -1, false);
        let field = vertical!(field, Down, |_: &TextField| 1, false);
        let field = vertical!(field, SelectUp, |_: &TextField| -1, true);
        let field = vertical!(field, SelectDown, |_: &TextField| 1, true);
        let field = vertical!(field, PageUp, |f: &TextField| -f.page(), false);
        let field = vertical!(field, PageDown, TextField::page, false);
        let field = vertical!(field, SelectPageUp, |f: &TextField| -f.page(), true);
        let field = vertical!(field, SelectPageDown, TextField::page, true);
        let field = edge!(field, Home, false, false);
        let field = edge!(field, End, true, false);
        let field = edge!(field, SelectHome, false, true);
        let field = edge!(field, SelectEnd, true, true);
        let field = on!(field, TextStart, |e| e.motion(Motion::Start, false));
        let field = on!(field, TextEnd, |e| e.motion(Motion::End, false));
        let field = on!(field, SelectTextStart, |e| e.motion(Motion::Start, true));
        let field = on!(field, SelectTextEnd, |e| e.motion(Motion::End, true));
        let field = on!(field, NewLine, |e| e.replace(None, "\n"));
        field.child(Text(cx.entity()))
    }
}
