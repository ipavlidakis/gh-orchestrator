//! The question before a draft is lost, on a drawn viewer window.

use super::*;
use crate::{
    commands::Commands, host::drawn_host, state::State, view::native_diff::tests::test_commands,
};
use gh_presentation::Link;
use gpui::{TestAppContext, VisualTestContext};

/// A viewer window as Linux and Windows open it, with `draft` as the unsent comment.
fn open(draft: &str, cx: &mut TestAppContext) -> WindowHandle<Viewer> {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    state.open_comment();
    state.writes.edit_body(draft.into());
    state.writes.dismiss();
    let window = cx.add_window(|window, cx| {
        guard_window(window, cx);
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.run_until_parked();
    window
}

fn still_open(window: WindowHandle<Viewer>, cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    window.update(cx, |_, _, _| ()).is_ok()
}

#[gpui::test]
fn closing_a_window_with_a_draft_asks_first(cx: &mut TestAppContext) {
    let window = open("Keep me", cx);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    assert!(!visual.simulate_close());
    cx.simulate_prompt_answer("Keep editing");
    assert!(still_open(window, cx));

    cx.update(|cx| close_window(window.into(), cx));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Discard");
    assert!(!still_open(window, cx));
}

#[gpui::test]
fn quitting_with_a_draft_asks_first(cx: &mut TestAppContext) {
    let window = open("Keep me", cx);
    assert!(!cx.update(|cx| quit_unless_drafting(vec![window], cx)));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep editing");
    assert!(still_open(window, cx));
}

#[gpui::test]
fn a_window_without_a_draft_closes_at_once(cx: &mut TestAppContext) {
    let window = open("  ", cx);
    cx.update(|cx| close_window(window.into(), cx));
    assert!(!still_open(window, cx));
    assert!(!cx.has_pending_prompt());
}
