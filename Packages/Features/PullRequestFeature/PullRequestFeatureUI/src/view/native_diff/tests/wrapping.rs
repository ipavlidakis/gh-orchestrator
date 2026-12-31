//! Long lines that break inside their column.
use super::*;
use crate::view::native_diff::{cards::Place, columns::advance};
use gpui::{Modifiers, MouseButton};

fn wrapped<'a>(cx: &'a mut TestAppContext, lines: usize) -> Test<'a> {
    let test = Test::new(cx, &[(PATH, added(lines, &"word ".repeat(60)))]);
    test.view.update(test.cx, |view, _| view.set_wrap(true));
    test.cx.update(|window, _| window.refresh());
    test.cx.run_until_parked();
    test
}

fn layout(view: &NativeDiff) -> Arc<Layout> {
    view.parsed[PATH].diff.as_ref().unwrap().1.clone()
}

#[gpui::test]
fn a_drag_from_a_later_visual_line_copies_without_breaks(cx: &mut TestAppContext) {
    let mut test = wrapped(cx, 3);
    // The font of the platform sets how many words fit in one visual line.
    let words = test.read(layout).wrap().unwrap() / 5;
    let height = test.read(layout).line_height(0);
    assert!(height >= 60.);
    // The code of the first line, below the file header.
    let gutter = 4. * advance() + 2.;
    let left = 12. + gutter + advance() + 1.;
    let top = (TOP + HEADER) as f32;
    let second = point(px(left), px(top + 30.));
    test.cx
        .simulate_mouse_down(second, MouseButton::Left, Modifiers::default());
    let end = point(px(880.), px(top + height - 10.));
    test.cx
        .simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    test.cx
        .simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    let view = test.view.clone();
    test.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.copy(&gh_design_system::Copy, window, cx)
        });
    });
    let copied = test.cx.read_from_clipboard().unwrap().text().unwrap();
    assert_eq!(copied, "word ".repeat(60 - words));
}

/// The line below the header of the first file.
fn first_line(view: &NativeDiff) -> usize {
    match view.files[0].place(view.scroll - view.tops[0]) {
        Place::Line(y) => layout(view).nearest(y as f32),
        Place::Card(..) => panic!("a card is at the top"),
    }
}

#[gpui::test]
fn a_resize_breaks_again_and_keeps_the_first_line(cx: &mut TestAppContext) {
    let mut test = wrapped(cx, 200);
    let top = f64::from(test.read(layout).top(100));
    test.view
        .update(test.cx, |view, cx| view.scroll_to(TOP + top + 45., cx));
    let line = test.read(first_line);
    let height = test.read(layout).line_height(line);
    test.cx.simulate_resize(size(px(500.), px(600.)));
    test.cx.run_until_parked();
    assert!(test.read(layout).line_height(line) > height);
    assert_eq!(test.read(first_line), line);
    // Without wrapping, each line is one visual line again.
    test.view.update(test.cx, |view, _| view.set_wrap(false));
    assert_eq!(test.read(layout).line_height(line), 20.);
    assert_eq!(test.read(first_line), line);
}

#[gpui::test]
fn opened_lines_at_the_top_stay_when_wrapped_lines_change_layout(cx: &mut TestAppContext) {
    let long = "word ".repeat(60);
    let patch = format!("@@ -300 +300 @@\n-old\n+l300 {long}");
    let mut test = Test::new(cx, &[(PATH, patch)]);
    let gap = test.read(|view| layout_diff(view).hunks[0].gap);
    test.state.expand_lines(PATH, gap, Toward::All);
    for read in test.state.drain() {
        if matches!(read.resource, Resource::FileText(..)) {
            let text: String = (1..=400).map(|line| format!("l{line} {long}\n")).collect();
            test.state.complete(read, Ok(json!({ "text": text })));
        }
    }
    test.sync();
    test.view.update(test.cx, |view, _| view.set_wrap(true));
    test.cx.update(|window, _| window.refresh());
    test.cx.run_until_parked();
    let top = f64::from(test.read(layout).top(100));
    test.view.update(test.cx, |view, cx| {
        view.keep_place();
        view.scroll_to(TOP + top + 25., cx);
    });
    // The line number at the top. All lines there are context, with one number in each layout.
    let number = |view: &NativeDiff| {
        let layout = layout(view);
        let (diff, line) = (layout_diff(view), first_line(view));
        let address = layout.address(diff, line, 0);
        address.or(layout.address(diff, line, 1)).unwrap().1
    };
    let first = test.read(number);
    for (split, hide_whitespace) in [(true, false), (false, true), (false, false)] {
        test.view
            .update(test.cx, |view, _| view.set_layout(split, hide_whitespace));
        test.state.files_version += 1;
        test.sync();
        assert!(test.read(layout).line_height(test.read(first_line)) > 20.);
        assert_eq!(test.read(number), first);
    }
}

fn layout_diff(view: &NativeDiff) -> &FileDiff {
    &view.parsed[PATH].diff.as_ref().unwrap().0
}
