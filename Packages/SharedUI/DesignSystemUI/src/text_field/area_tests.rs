//! A field of more than one line in a window without a screen.
use super::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, size};

struct Seen {
    field: Entity<TextField>,
    edited: Rc<RefCell<Vec<String>>>,
    submitted: Rc<RefCell<Vec<String>>>,
}

fn area<'a>(
    cx: &'a mut TestAppContext,
    value: &str,
    width: f32,
    height: f32,
) -> (Seen, &'a mut VisualTestContext) {
    let edited = Rc::new(RefCell::new(Vec::new()));
    let submitted = Rc::new(RefCell::new(Vec::new()));
    let (log, sent) = (edited.clone(), submitted.clone());
    let model = TextFieldModel {
        kind: TextFieldKind::Text,
        label: "Comment".into(),
        placeholder: "Write a comment".into(),
        value: value.into(),
    };
    cx.update(bind_text_field_keys);
    let (field, cx) = cx.add_window_view(|_, cx| {
        let edited = Box::new(move |value| log.borrow_mut().push(value));
        let submitted = Box::new(move |value| sent.borrow_mut().push(value));
        TextField::area(&model, edited, submitted, cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| window.focus(&field.focus_handle(cx), cx));
    cx.run_until_parked();
    let seen = Seen {
        field,
        edited,
        submitted,
    };
    (seen, cx)
}

impl Seen {
    fn head(&self, cx: &mut VisualTestContext) -> usize {
        self.field.read_with(cx, |field, _| field.editor.head())
    }

    fn selected(&self, cx: &mut VisualTestContext) -> String {
        self.field
            .read_with(cx, |field, _| field.editor.selected().to_owned())
    }

    fn value(&self, cx: &mut VisualTestContext) -> String {
        self.field
            .read_with(cx, |field, _| field.value().to_owned())
    }

    /// The window point of the middle of the row of byte `index`.
    fn at(&self, index: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
        self.field.read_with(cx, |field, _| {
            let area = field.area.as_ref().unwrap();
            let at = area.rows.position(index, false, area.height);
            let middle = point(px(0.), area.height / 2. - field.scroll);
            area.bounds.origin + at + middle
        })
    }
}

#[gpui::test]
fn enter_starts_a_line_and_ctrl_enter_submits(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "", 300., 200.);
    cx.simulate_input("one");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.simulate_keystrokes("shift-enter");
    assert!(seen.submitted.borrow().is_empty());
    cx.simulate_keystrokes(crate::text_field::area::SUBMIT);
    assert_eq!(*seen.submitted.borrow(), ["one\ntwo\n"]);
    assert_eq!(seen.value(cx), "one\ntwo\n");
    assert_eq!(seen.edited.borrow().last().unwrap(), "one\ntwo\n");
}

#[gpui::test]
fn up_and_down_keep_the_column_over_a_short_line(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "abcdef\ng\nhijklm", 300., 200.);
    cx.simulate_keystrokes("ctrl-home right right right right down");
    assert_eq!(seen.head(cx), 8);
    cx.simulate_keystrokes("down");
    assert_eq!(seen.head(cx), 13);
    cx.simulate_keystrokes("up up");
    assert_eq!(seen.head(cx), 4);
    // Past the first and the last row, to the ends of the text.
    cx.simulate_keystrokes("up");
    assert_eq!(seen.head(cx), 0);
    cx.simulate_keystrokes("pagedown");
    assert_eq!(seen.head(cx), 15);
}

#[gpui::test]
fn home_and_end_stay_on_the_drawn_row(cx: &mut TestAppContext) {
    let text = "aaaa bbbb cccc dddd eeee ffff";
    let (seen, cx) = area(cx, text, 90., 200.);
    let rows = seen.field.read_with(cx, |field, _| {
        let rows = &field.area.as_ref().unwrap().rows.rows;
        rows.iter()
            .map(|row| (row.start, row.end))
            .collect::<Vec<_>>()
    });
    assert!(rows.len() > 2, "{rows:?}");
    cx.simulate_keystrokes("ctrl-home down end");
    assert_eq!(seen.head(cx), rows[1].1);
    // The end of a wrapped row is also the start of the next one.
    cx.simulate_keystrokes("shift-home");
    assert_eq!(seen.selected(cx), &text[rows[1].0..rows[1].1]);
    cx.simulate_keystrokes("end down home");
    assert_eq!(seen.head(cx), rows[2].0);
}

#[gpui::test]
fn the_mouse_selects_over_lines(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "one two\nthree four\nfive", 300., 200.);
    let (start, end) = (seen.at(4, cx), seen.at(13, cx));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    assert_eq!(seen.selected(cx), "two\nthree");
    let position = seen.at(10, cx);
    cx.simulate_event(MouseDownEvent {
        position,
        click_count: 3,
        ..Default::default()
    });
    assert_eq!(seen.selected(cx), "three four");
    cx.simulate_keystrokes("ctrl-home shift-down shift-down");
    assert_eq!(seen.selected(cx), "one two\nthree four\n");
}

#[gpui::test]
fn the_view_follows_the_caret_and_the_wheel_moves_it(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, &"line\n".repeat(40), 300., 120.);
    let scroll = |cx: &mut VisualTestContext| seen.field.read_with(cx, |field, _| field.scroll);
    // The value from the owner puts the caret at the end.
    assert!(scroll(cx) > px(0.));
    cx.simulate_keystrokes("ctrl-home");
    assert_eq!(scroll(cx), px(0.));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(50.), px(50.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-60.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(scroll(cx), px(60.));
    cx.simulate_keystrokes("pagedown");
    cx.simulate_keystrokes("pagedown");
    let (top, height, caret) = seen.field.read_with(cx, |field, _| {
        let area = field.area.as_ref().unwrap();
        let at = area.rows.position(field.editor.head(), false, area.height);
        (field.scroll, area.bounds.size.height, at.y + area.height)
    });
    assert!(caret > top && caret <= top + height);
}

#[gpui::test]
fn a_paste_of_three_lines_is_one_step(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "start ", 300., 200.);
    cx.write_to_clipboard(ClipboardItem::new_string("a\r\n\tb\r\nc".into()));
    cx.simulate_keystrokes("ctrl-v");
    assert_eq!(seen.value(cx), "start a\n\tb\nc");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(seen.value(cx), "start ");
    cx.simulate_keystrokes("ctrl-y");
    assert_eq!(seen.value(cx), "start a\n\tb\nc");
}

#[gpui::test]
fn the_input_method_gets_the_position_of_each_line(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "ab\ncd", 300., 200.);
    let (first, second) = cx.update(|window, cx| {
        seen.field.update(cx, |field, cx| {
            let bounds = field.area.as_ref().unwrap().bounds;
            let at = |units: usize, field: &mut TextField, window: &mut Window, cx: &mut _| {
                gpui::EntityInputHandler::bounds_for_range(field, units..units, bounds, window, cx)
                    .unwrap()
            };
            (at(1, field, window, cx), at(4, field, window, cx))
        })
    });
    assert_eq!(second.origin.y - first.origin.y, first.size.height);
    assert_eq!(second.origin.x, first.origin.x);
}

/// GPUI draws before it dispatches a key, but not before a press. A press can
/// so read the rows of the text before the last key.
#[gpui::test]
fn a_press_between_an_edit_and_its_frame_stays_in_the_text(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, "one\ntwo\nthree", 300., 200.);
    let third = seen.at(10, cx);
    cx.update(|window, cx| {
        for keys in ["ctrl-a", "x"] {
            window.dispatch_keystroke(gpui::Keystroke::parse(keys).unwrap(), cx);
        }
        seen.field.update(cx, |field, cx| {
            let click = MouseDownEvent {
                position: third,
                click_count: 3,
                ..Default::default()
            };
            field.press(&click, window, cx);
        });
    });
    assert_eq!(
        (seen.value(cx), seen.selected(cx)),
        ("x".into(), "x".into())
    );
}

#[gpui::test]
fn a_drag_below_the_field_scrolls_with_each_move(cx: &mut TestAppContext) {
    let (seen, cx) = area(cx, &"line\n".repeat(40), 300., 120.);
    cx.simulate_keystrokes("ctrl-home");
    let start = seen.at(0, cx);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    let mut scrolled = px(0.);
    for x in [10., 12., 14.] {
        let below = point(px(x), px(200.));
        cx.simulate_mouse_move(below, Some(MouseButton::Left), Modifiers::default());
        let scroll = seen.field.read_with(cx, |field, _| field.scroll);
        assert!(scroll > scrolled, "{scroll:?}");
        scrolled = scroll;
    }
    assert!(seen.selected(cx).starts_with("line\n"));
}
