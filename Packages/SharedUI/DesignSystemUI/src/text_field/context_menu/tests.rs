use super::super::*;
use crate::{bind_menu_keys, menu_is_open, menu_layer};
use gh_presentation::menu::MenuEntry;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, size};

gpui::actions!(field_menu_test, [CloseSheet]);

/// A sheet around the field, which Escape closes.
struct Host {
    field: Entity<TextField>,
    closed: usize,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .key_context("Outer")
            .on_action(cx.listener(|host, _: &CloseSheet, _, _| host.closed += 1))
            .child(div().h(px(28.)).child(self.field.clone()))
            .child(menu_layer())
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    value: &str,
) -> (Entity<Host>, Entity<TextField>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("escape", CloseSheet, Some("Outer"))]);
        bind_text_field_keys(cx);
        bind_menu_keys(cx);
    });
    let model = TextFieldModel {
        kind: TextFieldKind::Text,
        label: "Name".into(),
        placeholder: "Type a name".into(),
        value: value.into(),
    };
    let (host, cx) = cx.add_window_view(|_, cx| Host {
        field: cx.new(|cx| TextField::new(&model, Box::new(|_| {}), cx)),
        closed: 0,
    });
    let field = host.read_with(cx, |host, _| host.field.clone());
    cx.simulate_resize(size(px(300.), px(300.)));
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    cx.run_until_parked();
    (host, field, cx)
}

/// The names of the entries that can be chosen.
fn offered(field: &Entity<TextField>, cx: &mut VisualTestContext) -> Vec<String> {
    let menu = field.update(cx, |field, cx| field.menu(cx));
    menu.entries
        .into_iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item(item) if item.enabled => Some(item.title),
            _ => None,
        })
        .collect()
}

fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn right_click(field: &Entity<TextField>, index: usize, cx: &mut VisualTestContext) {
    let at = field.read_with(cx, |field, _| {
        let (line, bounds) = field.layout.as_ref().unwrap();
        point(bounds.left() + line.x_for_index(index), bounds.center().y)
    });
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn each_entry_is_on_only_when_it_can_do_something(cx: &mut TestAppContext) {
    let (_, field, cx) = open(cx, "");
    assert_eq!(offered(&field, cx), Vec::<String>::new());
    cx.write_to_clipboard(ClipboardItem::new_string("one".into()));
    assert_eq!(offered(&field, cx), ["Paste"]);
    keys("ctrl-v", cx);
    assert_eq!(offered(&field, cx), ["Undo", "Paste", "Select all"]);
    keys("ctrl-a", cx);
    assert_eq!(offered(&field, cx), ["Undo", "Cut", "Copy", "Paste"]);
    keys("right ctrl-z", cx);
    assert_eq!(offered(&field, cx), ["Redo", "Paste"]);
}

#[gpui::test]
fn a_locked_field_offers_nothing_that_changes_it(cx: &mut TestAppContext) {
    let (_, field, cx) = open(cx, "one two");
    cx.write_to_clipboard(ClipboardItem::new_string("three".into()));
    field.update(cx, |field, cx| field.set_enabled(false, cx));
    cx.run_until_parked();
    assert_eq!(offered(&field, cx), ["Select all"]);
    right_click(&field, 1, cx);
    keys("down enter", cx);
    assert_eq!(offered(&field, cx), ["Copy"]);
}

#[gpui::test]
fn a_right_click_keeps_a_selection_that_it_hits(cx: &mut TestAppContext) {
    let (_, field, cx) = open(cx, "one two");
    keys("home shift-right shift-right shift-right", cx);
    right_click(&field, 1, cx);
    assert!(cx.update(|window, cx| menu_is_open(window, cx)));
    field.read_with(cx, |field, _| assert_eq!(field.editor.selected(), "one"));
    keys("escape", cx);
    right_click(&field, 5, cx);
    field.read_with(cx, |field, _| {
        assert_eq!(field.editor.selection(), 5..5);
    });
}

#[gpui::test]
fn the_keyboard_opens_the_menu_and_escape_closes_only_it(cx: &mut TestAppContext) {
    let (host, field, cx) = open(cx, "one");
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| field.focus_handle(cx).is_focused(window))
    };
    for key in ["shift-f10", "menu"] {
        keys(key, cx);
        assert!(cx.update(|window, cx| menu_is_open(window, cx)), "{key}");
        keys("escape", cx);
        assert!(!cx.update(|window, cx| menu_is_open(window, cx)), "{key}");
        assert!(focused(cx), "{key}");
    }
    assert_eq!(host.read_with(cx, |host, _| host.closed), 0);
    // "Select all" is the first entry that is on, then "Cut" after it.
    keys("shift-f10 down enter", cx);
    keys("shift-f10 down enter", cx);
    assert!(focused(cx));
    field.read_with(cx, |field, _| assert_eq!(field.value(), ""));
    assert_eq!(
        cx.read_from_clipboard().and_then(|item| item.text()),
        Some("one".into())
    );
    // Without the menu, Escape reaches the sheet.
    keys("escape", cx);
    assert_eq!(host.read_with(cx, |host, _| host.closed), 1);
}
