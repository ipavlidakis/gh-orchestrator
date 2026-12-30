//! The menu of a field: a right click, Shift+F10 or the menu key. A native field of
//! macOS brings its own.

use super::TextField;
use crate::{Copy, Cut, GpuiMenus, MenuPort, Paste};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem, MenuShortcut};
use gpui::{AppContext, Bounds, Context, MouseDownEvent, Pixels, Point, Window, point, px, size};

impl TextField {
    /// A right click in the selection keeps it. Elsewhere it moves the caret first.
    pub(super) fn context_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.apply_pending();
        // A locked field takes no focus, and its caret does not move.
        if self.enabled {
            window.focus(&self.focus, cx);
            self.settle();
            let (index, upstream) = self.hit(event.position);
            let selection = self.editor.selection();
            if selection.is_empty() || index < selection.start || index > selection.end {
                self.editor.move_to(index, false);
                self.set_upstream(upstream);
                self.changed(window, cx);
            }
        }
        self.open_menu(event.position, window, cx);
    }

    /// The menu below the caret, for the keyboard.
    pub(super) fn show_menu_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.caret_bottom();
        self.open_menu(at, window, cx);
    }

    fn caret_bottom(&self) -> Point<Pixels> {
        let head = self.editor.head();
        if let Some(area) = &self.area {
            let at = area.rows.position(head, area.upstream, area.height);
            return area.bounds.origin + at + point(px(0.), area.height - self.scroll);
        }
        match &self.layout {
            Some((line, bounds)) => {
                let x = if self.editor.text().is_empty() {
                    px(0.)
                } else {
                    line.x_for_index(head) - self.scroll
                };
                point(bounds.left() + x, bounds.bottom())
            }
            None => Point::default(),
        }
    }

    fn open_menu(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (handle, field, mut app) = (window.window_handle(), cx.weak_entity(), cx.to_async());
        let choose = move |choice: Option<String>| {
            let Some(choice) = choice else { return };
            // The window or the field can be gone by now.
            let _ = app.update_window(handle, |_, window, cx| {
                field.update(cx, |field, cx| field.choose(&choice, window, cx))
            });
        };
        let anchor = Bounds::new(at, size(px(0.), px(0.)));
        let model = self.menu(cx);
        GpuiMenus.show_menu(&model, anchor, window, cx, Box::new(choose));
    }

    /// Each entry is on only when it can do something.
    fn menu(&self, cx: &Context<Self>) -> Menu {
        let selected = self.editor.selected();
        let text = self.editor.text();
        let clipboard = || cx.read_from_clipboard().and_then(|item| item.text());
        let item = |id: &str, title: &str, key: &str, enabled: bool| {
            MenuEntry::Item(MenuItem {
                id: id.into(),
                title: title.into(),
                enabled,
                checked: false,
                shortcut: Some(MenuShortcut {
                    key: key.into(),
                    command: true,
                    shift: false,
                    option: false,
                    control: false,
                }),
            })
        };
        let on = self.enabled;
        Menu {
            title: "Edit text".into(),
            entries: vec![
                item("undo", "Undo", "z", on && self.editor.can_undo()),
                item("redo", "Redo", "y", on && self.editor.can_redo()),
                MenuEntry::Separator,
                item("cut", "Cut", "x", on && !selected.is_empty()),
                item("copy", "Copy", "c", !selected.is_empty()),
                item("paste", "Paste", "v", on && clipboard().is_some()),
                MenuEntry::Separator,
                item("all", "Select all", "a", selected.len() < text.len()),
            ],
        }
    }

    fn choose(&mut self, choice: &str, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            "undo" => self.edit(window, cx, |editor| editor.undo()),
            "redo" => self.edit(window, cx, |editor| editor.redo()),
            "cut" => self.cut(&Cut, window, cx),
            "copy" => self.copy(&Copy, window, cx),
            "paste" => self.paste(&Paste, window, cx),
            // Also in a locked field, whose text can then be copied.
            "all" => {
                self.settle();
                self.editor.select_all();
                self.changed(window, cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
