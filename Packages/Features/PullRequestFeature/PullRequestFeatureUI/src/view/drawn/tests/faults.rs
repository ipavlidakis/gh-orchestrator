//! Keys and marks of the drawn viewer.

use super::super::super::*;
use crate::view::delete::Asked;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::native_diff::tests::{answer, test_commands},
};
use gh_presentation::Link;
use gpui::{TestAppContext, VisualTestContext, px, size};

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Viewer>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(360.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    (viewer, cx)
}

fn tree(cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    cx.update(|window, _| window.debug_a11y_tree_json().unwrap())
}

#[gpui::test]
fn end_and_home_scroll_before_the_conversation_has_the_focus(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    // As the app does when the window opens.
    viewer.update_in(cx, |viewer, window, cx| viewer.focus(window, cx));
    cx.run_until_parked();
    // Only the header has this button, and the list draws only the rows in view.
    const TOP: &str = "Copy branch name";
    assert!(tree(cx).contains(TOP));
    cx.simulate_keystrokes("end");
    assert!(!tree(cx).contains(TOP));
    cx.simulate_keystrokes("home");
    assert!(tree(cx).contains(TOP));
}

#[gpui::test]
fn the_keys_do_not_scroll_behind_a_question(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    viewer.update(cx, |viewer, cx| {
        viewer.ask(Asked::Delete("comment".into()));
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("end");
    assert!(tree(cx).contains("Copy branch name"));
}

#[gpui::test]
fn a_change_that_github_has_not_confirmed_has_a_still_mark(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    cx.simulate_resize(size(px(1180.), px(2000.)));
    let attempt = viewer.update(cx, |viewer, cx| {
        viewer
            .state
            .select_section(gh_presentation::Section::Comments);
        answer(&mut viewer.state, "h1", None);
        let thread = viewer.state.threads.rows[0].id.clone();
        let attempt = viewer.state.resolve_thread(thread);
        cx.notify();
        attempt.expect("a thread to resolve")
    });
    assert!(tree(cx).contains("Updating the thread"));
    viewer.update(cx, |viewer, cx| {
        viewer.state.writes.uncertain(attempt.id);
        cx.notify();
    });
    let tree = tree(cx);
    assert!(!tree.contains("Updating the thread"), "{tree}");
    assert!(
        tree.contains("GitHub has yet to confirm this change"),
        "{tree}"
    );
}
