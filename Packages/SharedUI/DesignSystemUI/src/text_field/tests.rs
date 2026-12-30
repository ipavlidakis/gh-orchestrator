//! A field in a window without a screen.
use super::*;
use gpui::{
    EntityInputHandler, InputEvent, Modifiers, MouseUpEvent, TestAppContext, VisualTestContext,
    point, size,
};

fn field<'a>(
    cx: &'a mut TestAppContext,
    value: &str,
) -> (
    gpui::Entity<TextField>,
    Rc<RefCell<Vec<String>>>,
    &'a mut VisualTestContext,
) {
    let reported = Rc::new(RefCell::new(Vec::new()));
    let log = reported.clone();
    let model = TextFieldModel {
        kind: TextFieldKind::Text,
        label: "Name".into(),
        placeholder: "Type a name".into(),
        value: value.into(),
    };
    cx.update(bind_text_field_keys);
    let (field, cx) = cx.add_window_view(|_, cx| {
        let edited = Box::new(move |value| log.borrow_mut().push(value));
        TextField::new(&model, edited, cx)
    });
    cx.simulate_resize(size(px(200.), px(28.)));
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    cx.run_until_parked();
    (field, reported, cx)
}

/// The window point of the caret position before byte `index`.
fn at(field: &gpui::Entity<TextField>, index: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
    field.read_with(cx, |field, _| {
        let (line, bounds) = field.layout.as_ref().unwrap();
        let x = bounds.left() + line.x_for_index(index) - field.scroll;
        point(x, bounds.center().y)
    })
}

fn selected(field: &gpui::Entity<TextField>, cx: &mut VisualTestContext) -> String {
    field.read_with(cx, |field, _| field.editor.selected().to_owned())
}

#[gpui::test]
fn the_mouse_places_the_caret_and_selects(cx: &mut TestAppContext) {
    let (field, _, cx) = field(cx, "one two");
    let (start, end) = (at(&field, 1, cx), at(&field, 5, cx));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(selected(&field, cx), "ne t");
    // A move after the release selects nothing more.
    let after = at(&field, 7, cx);
    cx.simulate_mouse_move(after, None, Modifiers::default());
    assert_eq!(selected(&field, cx), "ne t");

    let word = at(&field, 5, cx);
    for (click_count, expected) in [(2, "two"), (3, "one two")] {
        cx.simulate_event(MouseDownEvent {
            position: word,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            position: word,
            click_count,
            ..Default::default()
        });
        assert_eq!(selected(&field, cx), expected);
    }
}

#[gpui::test]
fn a_click_between_two_frames_ends_the_drag(cx: &mut TestAppContext) {
    let (field, _, cx) = field(cx, "one two");
    let (start, after) = (at(&field, 1, cx), at(&field, 7, cx));
    // One update holds the press and the release, so no frame comes between.
    cx.update(|window, cx| {
        let down = MouseDownEvent {
            position: start,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(down.to_platform_input(), cx);
        let up = MouseUpEvent {
            position: start,
            click_count: 1,
            ..Default::default()
        };
        window.dispatch_event(up.to_platform_input(), cx);
    });
    assert!(!field.read_with(cx, |field, _| field.selecting));
    cx.simulate_mouse_move(after, None, Modifiers::default());
    assert_eq!(selected(&field, cx), "");

    // A release that never arrives, and a focus that leaves, also end it.
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(after, None, Modifiers::default());
    assert_eq!(selected(&field, cx), "");
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.update(|window, cx| window.blur(cx));
    cx.run_until_parked();
    assert!(!field.read_with(cx, |field, _| field.selecting));
}

#[gpui::test]
fn a_line_break_in_the_value_is_a_space(cx: &mut TestAppContext) {
    let (field, reported, cx) = field(cx, "a\nb");
    assert_eq!(
        field.read_with(cx, |field, _| field.value().to_owned()),
        "a b"
    );
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert!(reported.borrow().is_empty());
}

#[gpui::test]
fn an_input_method_reports_only_the_committed_text(cx: &mut TestAppContext) {
    let (field, reported, cx) = field(cx, "");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "ni", None, window, cx);
            assert_eq!(field.marked_text_range(window, cx), Some(0..2));
        });
    });
    cx.run_until_parked();
    assert!(reported.borrow().is_empty());
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "日", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(*reported.borrow(), ["日"]);
}

#[gpui::test]
fn a_disabled_field_takes_no_edit(cx: &mut TestAppContext) {
    let (field, reported, cx) = field(cx, "kept");
    field.update(cx, |field, cx| field.set_enabled(false, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("end backspace ctrl-a ctrl-x");
    cx.simulate_input("more");
    cx.run_until_parked();
    assert_eq!(
        field.read_with(cx, |field, _| field.value().to_owned()),
        "kept"
    );
    assert!(reported.borrow().is_empty());
}

#[gpui::test]
fn a_long_value_scrolls_to_the_caret(cx: &mut TestAppContext) {
    let (field, _, cx) = field(cx, &"wide ".repeat(40));
    let scroll = |cx: &mut VisualTestContext| field.read_with(cx, |field, _| field.scroll);
    assert!(scroll(cx) > px(200.));
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert_eq!(scroll(cx), px(0.));
}

/// Windows may send a line break as the text of a key. A paste is another path.
#[gpui::test]
fn a_line_break_as_key_text_is_not_typed(cx: &mut TestAppContext) {
    let (field, reported, cx) = field(cx, "a");
    cx.simulate_keystrokes("end enter");
    for text in ["\r", "\n", "\r\n"] {
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, text, window, cx);
            });
        });
    }
    cx.run_until_parked();
    assert_eq!(
        field.read_with(cx, |field, _| field.value().to_owned()),
        "a"
    );
    assert!(reported.borrow().is_empty());
}

#[gpui::test]
fn a_click_in_a_search_field_lands_after_its_magnifying_glass(cx: &mut TestAppContext) {
    let model = TextFieldModel {
        kind: TextFieldKind::Search,
        label: "Filter".into(),
        placeholder: "Filter files…".into(),
        value: "one two".into(),
    };
    let (field, cx) =
        cx.add_window_view(|_, cx| TextField::new(&model, Box::new(|_: String| {}), cx));
    cx.simulate_resize(size(px(200.), px(28.)));
    cx.run_until_parked();
    // The border, the padding, the icon and the gap come before the text.
    let text_left = px(2. + 8. + 12. + 5.);
    let before_t = field.read_with(cx, |field, _| {
        let (line, bounds) = field.layout.as_ref().unwrap();
        assert_eq!(bounds.left(), text_left);
        line.x_for_index(4)
    });
    let click = point(text_left + before_t, px(14.));
    cx.simulate_mouse_down(click, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(click, MouseButton::Left, Modifiers::default());
    assert_eq!(field.read_with(cx, |field, _| field.editor.head()), 4);
}
