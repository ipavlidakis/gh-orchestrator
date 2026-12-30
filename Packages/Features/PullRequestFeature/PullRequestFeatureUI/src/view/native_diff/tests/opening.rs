//! Where the diff opens, and the wheel over a file header.
use super::*;

/// Marks the files of these positions as viewed, as a later read of the files does.
fn view_files(test: &mut Test<'_>, viewed: impl Fn(usize) -> bool) {
    for (index, file) in test.state.files.rows.iter_mut().enumerate() {
        let state = if viewed(index) { "VIEWED" } else { "UNVIEWED" };
        file.viewer_viewed_state = state.into();
    }
    test.state.files_version += 1;
    test.sync();
}

/// The position of the file whose header is at the top, and whether it is at its start.
fn place(test: &mut Test<'_>) -> (usize, bool) {
    test.read(|view| {
        let index = view.file_at(view.scroll).unwrap();
        let start = if index == 0 { 0. } else { view.tops[index] };
        (index, view.scroll == start)
    })
}

#[gpui::test]
fn the_files_open_at_the_first_file_that_is_not_folded(cx: &mut TestAppContext) {
    let patches = [(PATH, added(100, "x")), (NEXT, added(100, "y"))];
    let mut test = Test::new(cx, &patches);
    assert!(test.state.files.rows.len() > 1);
    view_files(&mut test, |index| index == 0);
    assert_eq!(place(&mut test), (1, true));
    // A later read corrects the start while the person has not acted.
    view_files(&mut test, |_| false);
    assert_eq!(place(&mut test), (0, true));
    // With every file folded, the first one is shown.
    view_files(&mut test, |_| true);
    assert_eq!(place(&mut test), (0, true));
}

#[gpui::test]
fn the_start_follows_the_order_of_the_diff(cx: &mut TestAppContext) {
    let patches = [(PATH, added(100, "x")), (NEXT, added(100, "y"))];
    let mut test = Test::new(cx, &patches);
    let mut paths: Vec<_> = (test.state.files.rows.iter())
        .map(|file| file.path.clone())
        .collect();
    paths.reverse();
    test.state
        .files
        .rows
        .last_mut()
        .unwrap()
        .viewer_viewed_state = "VIEWED".into();
    test.state.files_version += 1;
    let state = &test.state;
    test.view.update(test.cx, |view, cx| {
        view.sync(state, &paths, 1, cx);
        assert_eq!(
            view.files[view.file_at(view.scroll).unwrap()].path,
            paths[1]
        );
    });
}

#[gpui::test]
fn a_person_who_acted_keeps_the_place(cx: &mut TestAppContext) {
    let patches = [(PATH, added(100, "x")), (NEXT, added(100, "y"))];
    let act: [fn(&mut VisualTestContext); 2] = [
        |cx| cx.simulate_click(point(px(450.), px(300.)), Default::default()),
        |cx| {
            cx.simulate_event(ScrollEvent {
                position: point(px(450.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-30.))),
                ..Default::default()
            });
        },
    ];
    for act in act {
        let mut test = Test::new(cx, &patches);
        test.cx.update(|window, _| window.refresh());
        test.cx.run_until_parked();
        act(test.cx);
        test.cx.run_until_parked();
        let before = test.read(|view| view.file_at(view.scroll));
        view_files(&mut test, |index| index == 0);
        assert_eq!(test.read(|view| view.file_at(view.scroll)), before);
    }
}

#[gpui::test]
fn a_change_of_viewed_moves_nothing(cx: &mut TestAppContext) {
    let patches = [(PATH, added(100, "x")), (NEXT, added(100, "y"))];
    let mut test = Test::new(cx, &patches);
    let first = test.state.files.rows[0].path.clone();
    test.state.select_section(gh_presentation::Section::Files);
    assert!(test.state.begin_file_viewed(&first).is_some());
    test.sync();
    view_files(&mut test, |index| index == 0);
    assert_eq!(place(&mut test), (0, true));
}

#[gpui::test]
fn the_wheel_over_a_header_scrolls_and_a_click_does_not_reach_the_code(cx: &mut TestAppContext) {
    let long = "x".repeat(200);
    let patches = [(PATH, added(300, &long)), (NEXT, added(300, "y"))];
    let mut test = Test::new(cx, &patches);
    test.cx.update(|window, _| window.refresh());
    test.cx.run_until_parked();
    let wheel = |test: &mut Test<'_>, x: f32| {
        let before = test.read(|view| view.scroll);
        test.cx.simulate_event(ScrollEvent {
            position: point(px(x), px(30.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            ..Default::default()
        });
        test.cx.run_until_parked();
        assert_eq!(test.read(|view| view.scroll), before + 100., "at x {x}");
    };
    // The title, the counts and the "Viewed" button, first where the header starts and then
    // where it stays at the top.
    for x in [200., 760., 840.] {
        wheel(&mut test, x);
    }
    test.view
        .update(test.cx, |view, cx| view.scroll_to(1_000., cx));
    test.cx.run_until_parked();
    for x in [200., 760., 840.] {
        wheel(&mut test, x);
    }
    // Sideways, the header moves the code of its file.
    test.cx.simulate_event(ScrollEvent {
        position: point(px(200.), px(30.)),
        delta: ScrollDelta::Pixels(point(px(-100.), px(0.))),
        ..Default::default()
    });
    test.cx.run_until_parked();
    test.read(|view| assert_eq!(view.parsed[&SharedString::from(PATH)].left, 100.));
    // Between the counts and the button, over a line of the code.
    test.cx
        .simulate_click(point(px(790.), px(30.)), Default::default());
    test.cx.run_until_parked();
    test.read(|view| assert!(view.text.is_none() && view.lines.is_none()));
}
