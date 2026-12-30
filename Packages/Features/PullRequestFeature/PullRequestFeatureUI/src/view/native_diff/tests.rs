//! The view with real states, without a screen. The host functions do nothing.
use super::*;
use crate::{commands::Commands, host::NativeHost};
use gh_presentation::{Lines, Link};
use gpui::{
    ClipboardItem, RenderImage, ScrollDelta, TestAppContext, VisualTestContext, point, size,
};
use pull_request_feature_core::{
    fixture::{self, base64},
    review::Side,
};
use serde_json::{Value, json};
use std::rc::Rc;

const PATH: &str = "Sources/Branches.swift";
const NEXT: &str = "Tests/BranchCache/Fixtures/BranchCacheTests.swift";

/// Commands and a host that do nothing.
pub(crate) fn test_commands() -> Commands {
    let native_host = NativeHost {
        drawn: false,
        writes: crate::host::Writes::ALL,
        supports_toolbar_glass: |_| false,
        layout_toolbar_glass: |_, _, _, _| {},
        draw_toolbar_outline: |_, _, _, _| {},
        layout: |_, _, _, _| {},
        document: |_, _, _, _, _| {},
        review_sheet: |_, _| {},
        layout_file_footer: |_, _, _| {},
        focus: |_, _, _, _| false,
        focus_footer: |_, _| {},
        focus_native: |_| {},
        hide_file_footer: |_| {},
        digest: |_| None,
        relative_time: |_| String::new(),
        thread_title: str::to_owned,
        announce: |_| {},
        cards: |_, _, _| {},
        card: |_, _, _, _, _| None,
        draw_card: |_, _, _, _| None,
        drop_card: |_, _| {},
        frame: |content, _, _| content,
        load_avatar: |_, _| {},
        load_image: |_, _| {},
    };
    Commands {
        handle: |_, _| None,
        sheet_action: Rc::new(|_, _, _, _| {}),
        drive: Rc::new(|_, _| {}),
        open_browser: Rc::new(|_, _| {}),
        open_link: Rc::new(|_, _| {}),
        set_task: Rc::new(|_, _, _| {}),
        open_review: |_, _| {},
        resume_review: Rc::new(|_, _| {}),
        change_lifecycle: Rc::new(|_, _, _| {}),
        resolve_thread: Rc::new(|_, _, _| {}),
        react: Rc::new(|_, _, _, _| {}),
        delete_comment: Rc::new(|_, _, _| {}),
        rename: Rc::new(|_, _, _, _| {}),
        read_actions: Rc::new(|_, _, _| {}),
        appearance: || (false, true),
        compare_names: str::cmp,
        show_menu: |_, _, _, _, _| {},
        mount_text_field: |_, _, _, _| None,
        set_viewed: Rc::new(|_, _, _| {}),
        line_comment: |_, _, _, _| {},
        submit_picker: Rc::new(|_, _| {}),
        failure: |_| String::new(),
        native_host,
    }
}

fn install(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(test_commands()));
}

/// An added file with lines of one text.
fn added(lines: usize, text: &str) -> String {
    format!(
        "@@ -0,0 +1,{lines} @@{}",
        format!("\n+{text}").repeat(lines)
    )
}

/// Completes the reads of the state for a head commit. Without patches, their read stays open.
pub(crate) fn answer(state: &mut State, head: &str, patches: Option<&[(&str, String)]>) {
    for _ in 0..8 {
        for read in state.drain() {
            let mut value = fixture::response(&read);
            match (&read.resource, patches) {
                (Resource::Summary | Resource::Files, _) => value["headRefOid"] = head.into(),
                (Resource::Patch, None) => continue,
                (Resource::Patch, Some(patches)) => {
                    let row = |(path, text): &(&str, String)| json!({"filename":path,"sha":head,"patch":text});
                    let rows: Vec<_> = patches.iter().map(row).collect();
                    value["bytes"] = base64(Value::from(rows).to_string().as_bytes()).into();
                }
                _ => {}
            }
            state.complete(read, Ok(value));
        }
    }
}

struct Test<'a> {
    state: State,
    view: Entity<NativeDiff>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Test<'a> {
    fn new(cx: &'a mut TestAppContext, patches: &[(&str, String)]) -> Self {
        install(cx);
        let link = Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap();
        let mut state = State::new(link);
        answer(&mut state, "h1", Some(patches));
        let (view, cx) = cx.add_window_view(|_, cx| NativeDiff::new(1, cx));
        cx.simulate_resize(size(px(900.), px(600.)));
        let mut test = Self { state, view, cx };
        test.sync();
        test
    }

    /// The state change that `sync` sees before a background task ends.
    fn take(&mut self) {
        let paths: Vec<_> = self
            .state
            .files
            .rows
            .iter()
            .map(|file| file.path.clone())
            .collect();
        let state = &self.state;
        self.view
            .update(self.cx, |view, cx| view.sync(state, &paths, 0, cx));
    }

    fn sync(&mut self) {
        self.take();
        self.cx.run_until_parked();
    }

    fn read<T>(&mut self, read: impl FnOnce(&NativeDiff) -> T) -> T {
        self.view.read_with(self.cx, |view, _| read(view))
    }

    /// The text of the first line, or the message.
    fn text(&mut self) -> String {
        self.read(|view| match &view.files[0].body {
            Body::Message(text) => text.to_string(),
            Body::Diff(diff, _) => diff.line(diff.rows[0]).to_owned(),
        })
    }

    /// Presses the number of the first line, and returns whether it is selected.
    fn press_number(&mut self) -> bool {
        self.view.update(self.cx, |view, _| {
            view.press_number(first(), false);
            view.lines.is_some()
        })
    }

    /// Whether the first line has the button for a comment.
    fn comment_button(&mut self) -> bool {
        self.view.update(self.cx, |view, _| {
            view.pointer.hover = Some(first());
            let palette =
                gh_design_system::Palette::for_window(gpui::WindowAppearance::Light, true);
            view.comment_button(palette).is_some()
        })
    }
}

fn first() -> pointer::Hit {
    pointer::Hit {
        file: 0,
        line: 0,
        column: 0,
        x: 0.,
        on_number: true,
    }
}

#[gpui::test]
fn a_new_head_never_accepts_a_comment_on_the_old_text(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, added(40, "old"))]);
    assert!(test.press_number() && test.comment_button());

    // The patch of the new head is on its way. The old text stays, but only to read.
    test.state.refresh_window();
    answer(&mut test.state, "h2", None);
    test.sync();
    assert_eq!(test.text(), "old");
    assert!(test.read(|view| view.lines.is_none()));
    assert!(!test.press_number() && !test.comment_button());

    // The patch is in the state, and the background task did not end.
    answer(&mut test.state, "h2", Some(&[(PATH, added(40, "new"))]));
    let read = |patch| json!([{"filename":PATH,"sha":"h2","patch":patch}]);
    test.state.patches = serde_json::from_value(read(added(40, "new"))).unwrap();
    test.state.files_version += 1;
    test.take();
    assert_eq!(test.text(), "old");
    assert!(!test.press_number() && !test.comment_button());

    test.cx.run_until_parked();
    assert_eq!(test.text(), "new");
    assert!(test.read(|view| view.lines.is_none()));
    assert!(test.press_number() && test.comment_button());
}

#[gpui::test]
fn the_same_text_of_a_new_head_stays_without_a_new_parse(cx: &mut TestAppContext) {
    let patches = [(PATH, added(40, "same"))];
    let mut test = Test::new(cx, &patches);
    let diff = |view: &NativeDiff| view.parsed[PATH].diff.as_ref().unwrap().0.clone();
    let before = test.read(diff);
    test.state.refresh_window();
    answer(&mut test.state, "h2", Some(&patches));
    test.take();
    assert!(Arc::ptr_eq(&before, &test.read(diff)));
    assert!(test.press_number() && test.comment_button());
}

#[gpui::test]
fn a_link_waits_for_the_text_of_the_new_head(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, added(400, "old"))]);
    test.state.refresh_window();
    answer(&mut test.state, "h2", None);
    test.sync();
    test.view.update(test.cx, |view, _| {
        // As a link does.
        view.touched = true;
        view.target = Some(FileFocus {
            path: PATH.into(),
            lines: Some(Lines {
                left: false,
                first: 300,
                last: 300,
            }),
        });
        view.reveal();
        assert!(view.target.is_some() && view.lines.is_none());
    });
    let row = json!([{"filename":PATH,"sha":"h2","patch":added(400, "new")}]);
    test.state.patches = serde_json::from_value(row).unwrap();
    test.state.files_version += 1;
    test.sync();
    let lines = lines::Selected::new(PATH.into(), [(Side::Right, 300); 2]);
    assert_eq!(test.read(|view| view.lines.clone()), Some(lines));
    assert!(test.read(|view| view.scroll) > 5_000.);
}

#[gpui::test]
fn the_files_open_at_an_open_file_whatever_file_the_state_selects(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, added(400, "a")), (NEXT, added(400, "b"))]);
    // The tree can list the file that GitHub names first below another one.
    let selected = test.state.selected.as_ref().unwrap().path.clone();
    let mut paths: Vec<_> = test
        .state
        .files
        .rows
        .iter()
        .map(|file| file.path.clone())
        .collect();
    paths.sort_by_key(|path| *path == selected);
    let view = test.cx.new(|cx| NativeDiff::new(2, cx));
    view.update(test.cx, |view, cx| {
        view.sync(&test.state, &paths, 0, cx);
        let first = view.files.iter().position(|file| file.open).unwrap();
        assert_eq!(view.file_at(view.scroll), Some(first));
    });
    test.state.focus_file(selected);
    view.update(test.cx, |view, cx| {
        view.sync(&test.state, &paths, 0, cx);
        assert!(view.scroll > 0., "a chosen file is shown");
    });
}

#[gpui::test]
fn a_missing_diff_has_a_true_message(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, "not a patch".into())]);
    assert_eq!(test.text(), "The diff from GitHub could not be read");

    test.state.refresh_window();
    answer(&mut test.state, "h2", None);
    test.sync();
    let failure = "The diff could not be loaded.".to_owned();
    test.state.errors.insert(Resource::Patch, failure);
    test.sync();
    assert_eq!(test.text(), "The diff could not be loaded");
}

#[gpui::test]
fn a_file_that_collapses_stays_at_the_top(cx: &mut TestAppContext) {
    let patches = [(PATH, added(300, "x")), (NEXT, added(300, "y"))];
    let mut test = Test::new(cx, &patches);
    // This file is viewed, so it starts collapsed.
    test.state.toggle_file(NEXT);
    test.sync();
    test.view
        .update(test.cx, |view, cx| view.scroll_to(5_000., cx));
    test.state.toggle_file(PATH);
    test.sync();
    assert_eq!(test.read(|view| view.scroll), TOP);
}

#[gpui::test]
fn a_resize_draws_again_and_limits_the_horizontal_position(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, added(40, &"x".repeat(200)))]);
    test.cx.simulate_event(ScrollEvent {
        position: point(px(400.), px(300.)),
        delta: ScrollDelta::Pixels(point(px(-9_000.), px(0.))),
        ..Default::default()
    });
    let left = |view: &NativeDiff| view.parsed[PATH].left;
    let before = test.read(left);
    assert!(before > 500.);
    let drawn = Rc::new(std::cell::Cell::new(0));
    let count = drawn.clone();
    let view = test.view.clone();
    let _watch = test
        .cx
        .update(|_, cx| cx.observe(&view, move |_, _| count.set(count.get() + 1)));
    test.cx.simulate_resize(size(px(1_200.), px(700.)));
    test.cx.run_until_parked();
    // One more frame, and not a loop.
    assert_eq!(drawn.get(), 1);
    assert_eq!(
        test.read(|view| view.bounds.size),
        size(px(1_200.), px(700.))
    );
    assert!((test.read(left) - (before - 300.)).abs() < 1.);
    test.cx.simulate_resize(size(px(3_600.), px(700.)));
    test.cx.run_until_parked();
    assert_eq!(test.read(left), 0.);
}

#[gpui::test]
fn a_deleted_file_copies_in_two_columns(cx: &mut TestAppContext) {
    let test = Test::new(cx, &[(PATH, "@@ -1,2 +0,0 @@\n-one\n-two".into())]);
    test.cx
        .write_to_clipboard(ClipboardItem::new_string("keep".into()));
    let view = test.view.clone();
    let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().unwrap().text().unwrap();
    test.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_split(true);
            let hit = pointer::Hit {
                column: 1,
                ..first()
            };
            view.press_text(hit, (0, 0), 1, false);
            view.text.as_mut().unwrap().head = (1, 0);
            view.copy(&gh_design_system::Copy, window, cx);
        });
    });
    assert_eq!(copied(test.cx), "keep");
    test.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.select_all(&gh_design_system::SelectAll, window, cx);
            view.copy(&gh_design_system::Copy, window, cx);
        });
    });
    assert_eq!(copied(test.cx), "one\ntwo");
}

#[gpui::test]
fn cards_scroll_the_code_and_go_away_with_the_last_thread(cx: &mut TestAppContext) {
    let mut test = Test::new(cx, &[(PATH, added(40, &"x".repeat(200)))]);
    let id = test.read(|view| view.files[0].slots[0].id.clone());
    test.view.update(test.cx, |view, cx| {
        view.card_scroll(&id, (-90., 10.), cx);
        assert_eq!((view.parsed[PATH].left, view.scroll), (90., 0.));
        view.card_scroll(&id, (-5., -70.), cx);
        assert_eq!((view.parsed[PATH].left, view.scroll), (90., 70.));
    });
    // A picture stands for the native view, which only the real host can make.
    test.view.update(test.cx, |view, _| {
        let picture = Arc::new(RenderImage::new(Vec::new()));
        view.cards.pictures.insert(id, picture);
    });
    test.state.file_threads.rows.clear();
    test.state.files_version += 1;
    test.sync();
    assert!(test.read(|view| view.cards.pictures.is_empty()));
}

/// Marks the files of these positions as viewed, as a later read of the files does.
fn view_files(test: &mut Test<'_>, viewed: impl Fn(usize) -> bool) {
    for (index, file) in test.state.files.rows.iter_mut().enumerate() {
        let state = if viewed(index) {
            "VIEWED"
        } else {
            "UNVIEWED"
        };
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
    test.state.files.rows.last_mut().unwrap().viewer_viewed_state = "VIEWED".into();
    test.state.files_version += 1;
    let state = &test.state;
    test.view.update(test.cx, |view, cx| {
        view.sync(state, &paths, 1, cx);
        assert_eq!(view.files[view.file_at(view.scroll).unwrap()].path, paths[1]);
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
