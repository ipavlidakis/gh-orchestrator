//! A text field that GPUI draws, for systems without a native field in the app.
//! macOS keeps its AppKit field.

mod boundaries;
mod editor;
mod element;
mod input;
mod port;

pub use port::GpuiControls;

use crate::{Copy, Cut, Palette, Paste, SelectAll, TextFieldKind, TextFieldModel, radius};
use editor::{Editor, Motion};
use gpui::{
    App, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, KeyBinding, MouseButton,
    MouseDownEvent, Pixels, Point, Render, Rgba, Role, ShapedLine, SharedString, Window, div,
    prelude::*, px,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

gpui::actions!(
    gh_text_field,
    [
        Left,
        Right,
        WordLeft,
        WordRight,
        Home,
        End,
        SelectLeft,
        SelectRight,
        SelectWordLeft,
        SelectWordRight,
        SelectHome,
        SelectEnd,
        Backspace,
        Delete,
        DeleteWordLeft,
        DeleteWordRight,
        Undo,
        Redo
    ]
);

const CONTEXT: &str = "GhTextField";

/// Binds the keys of every field with the shortcuts of Linux and Windows. Call
/// it once. Up, Down and Enter stay free for the view around a field.
pub fn bind_text_field_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    macro_rules! bind {
        ($($key:literal => $action:ident),+ $(,)?) => {
            cx.bind_keys([$(KeyBinding::new($key, $action, context)),+])
        };
    }
    bind!(
        "left" => Left, "right" => Right, "home" => Home, "end" => End,
        "ctrl-left" => WordLeft, "ctrl-right" => WordRight,
        "shift-left" => SelectLeft, "shift-right" => SelectRight,
        "shift-home" => SelectHome, "shift-end" => SelectEnd,
        "ctrl-shift-left" => SelectWordLeft, "ctrl-shift-right" => SelectWordRight,
        "backspace" => Backspace, "shift-backspace" => Backspace, "delete" => Delete,
        "ctrl-backspace" => DeleteWordLeft, "ctrl-delete" => DeleteWordRight,
        "ctrl-a" => SelectAll,
        "ctrl-c" => Copy, "ctrl-insert" => Copy,
        "ctrl-x" => Cut, "shift-delete" => Cut,
        "ctrl-v" => Paste, "shift-insert" => Paste,
        "ctrl-z" => Undo, "ctrl-y" => Redo, "ctrl-shift-z" => Redo,
    );
}

pub struct TextField {
    kind: TextFieldKind,
    label: SharedString,
    placeholder: SharedString,
    editor: Editor,
    focus: FocusHandle,
    enabled: bool,
    selecting: bool,
    scroll: Pixels,
    layout: Option<(ShapedLine, gpui::Bounds<Pixels>)>,
    edited: Rc<dyn Fn(String)>,
    /// The value that the owner last saw.
    reported: String,
    /// A value from the handle, which has no access to the app.
    pending: Rc<RefCell<Option<String>>>,
    background: Rc<Cell<Option<Rgba>>>,
}

impl TextField {
    /// The callback runs after the event, on the UI thread, outside any update.
    pub fn new(
        model: &TextFieldModel,
        edited: Box<dyn Fn(String)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Editor::default();
        editor.set_value(&model.value);
        Self {
            kind: model.kind,
            label: model.label.clone().into(),
            placeholder: model.placeholder.clone().into(),
            reported: editor.text().to_owned(),
            editor,
            focus: cx.focus_handle().tab_stop(true),
            enabled: true,
            selecting: false,
            scroll: px(0.),
            layout: None,
            edited: edited.into(),
            pending: Rc::default(),
            background: Rc::default(),
        }
    }

    pub fn value(&self) -> &str {
        self.editor.text()
    }

    /// A disabled field shows its value and takes no focus and no edit.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        self.focus = self.focus.clone().tab_stop(enabled);
        cx.notify();
    }

    fn apply_pending(&mut self) {
        if let Some(value) = self.pending.borrow_mut().take() {
            self.editor.set_value(&value);
            self.reported = self.editor.text().to_owned();
        }
    }

    /// Shows a change of the caret or the text, and reports a new value. A
    /// composed text is not a value yet.
    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.marked().is_none() && self.reported != self.editor.text() {
            self.reported = self.editor.text().to_owned();
            let (edited, value) = (self.edited.clone(), self.reported.clone());
            cx.spawn(async move |_, _| edited(value)).detach();
        }
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn edit(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Editor),
    ) {
        if self.enabled {
            self.apply_pending();
            edit(&mut self.editor);
            self.changed(window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.selected().is_empty() {
            let text = self.editor.selected().to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if self.enabled {
            self.copy(&Copy, window, cx);
            self.edit(window, cx, |editor| {
                if !editor.selected().is_empty() {
                    editor.replace(None, "");
                }
            });
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.edit(window, cx, |editor| editor.replace(None, &text));
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled {
            return;
        }
        window.focus(&self.focus, cx);
        let index = self.index_at(event.position);
        match event.click_count {
            1 => {
                self.selecting = true;
                self.editor.move_to(index, event.modifiers.shift);
            }
            2 => self.editor.select_word(index),
            _ => self.editor.select_all(),
        }
        self.changed(window, cx);
    }

    fn drag(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let index = self.index_at(position);
        self.editor.move_to(index, true);
        self.changed(window, cx);
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_pending();
        let p = Palette::for_window(window.appearance(), true);
        let focused = self.focus.is_focused(window) && self.enabled;
        // A drag ends when the focus leaves the field.
        self.selecting &= focused;
        let role = match self.kind {
            TextFieldKind::Text => Role::TextInput,
            TextFieldKind::Search => Role::SearchInput,
        };
        macro_rules! on {
            ($field:ident, $action:ty, $edit:expr) => {
                $field.on_action(
                    cx.listener(|field, _: &$action, window, cx| field.edit(window, cx, $edit)),
                )
            };
        }
        let field = div()
            .id("gh-text-field")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(role)
            .aria_label(self.label.clone())
            .aria_value(self.editor.text().to_owned())
            .aria_placeholder(self.placeholder.clone())
            .size_full()
            .flex()
            .items_center()
            .px(px(8.))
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
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste));
        let field = on!(field, Left, |e| e.motion(Motion::Left, false));
        let field = on!(field, Right, |e| e.motion(Motion::Right, false));
        let field = on!(field, WordLeft, |e| e.motion(Motion::WordLeft, false));
        let field = on!(field, WordRight, |e| e.motion(Motion::WordRight, false));
        let field = on!(field, Home, |e| e.motion(Motion::Start, false));
        let field = on!(field, End, |e| e.motion(Motion::End, false));
        let field = on!(field, SelectLeft, |e| e.motion(Motion::Left, true));
        let field = on!(field, SelectRight, |e| e.motion(Motion::Right, true));
        let field = on!(field, SelectWordLeft, |e| e.motion(Motion::WordLeft, true));
        let field = on!(field, SelectWordRight, |e| e
            .motion(Motion::WordRight, true));
        let field = on!(field, SelectHome, |e| e.motion(Motion::Start, true));
        let field = on!(field, SelectEnd, |e| e.motion(Motion::End, true));
        let field = on!(field, SelectAll, Editor::select_all);
        let field = on!(field, Backspace, |e| e.delete(Motion::Left));
        let field = on!(field, Delete, |e| e.delete(Motion::Right));
        let field = on!(field, DeleteWordLeft, |e| e.delete(Motion::WordLeft));
        let field = on!(field, DeleteWordRight, |e| e.delete(Motion::WordRight));
        let field = on!(field, Undo, Editor::undo);
        let field = on!(field, Redo, Editor::redo);
        div()
            .size_full()
            .when_some(self.background.get(), |wrapper, color| wrapper.bg(color))
            .child(field.child(element::Line(cx.entity())))
    }
}

#[cfg(test)]
mod tests;
