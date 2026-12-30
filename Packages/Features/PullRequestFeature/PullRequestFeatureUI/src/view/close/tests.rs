//! The question before a draft is lost, on a drawn viewer window.

use super::*;
use crate::view::composer::{SHEET, SheetCancel};
use crate::{
    commands::Commands, host::drawn_host, state::State, view::native_diff::tests::test_commands,
};
use gh_design_system::{Press, Tab, bind_text_field_keys};
use gh_presentation::Link;
use gpui::{KeyBinding, TestAppContext, VisualTestContext};

/// A viewer window as Linux and Windows open it, with `draft` as the unsent comment.
fn open(draft: &str, cx: &mut TestAppContext) -> WindowHandle<Viewer> {
    cx.update(|cx| {
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("enter", Press, None),
            KeyBinding::new("escape", SheetCancel, Some(SHEET)),
        ]);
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

fn asks(window: WindowHandle<Viewer>, cx: &mut TestAppContext) -> bool {
    cx.run_until_parked();
    window
        .update(cx, |viewer, _, _| viewer.question.is_some())
        .unwrap()
}

fn keys(window: WindowHandle<Viewer>, keys: &str, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(window.into(), keys);
    cx.run_until_parked();
}

#[gpui::test]
fn closing_a_window_with_a_draft_asks_first(cx: &mut TestAppContext) {
    let window = open("Keep me", cx);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    // Escape and Return keep the draft.
    for key in ["escape", "enter"] {
        assert!(!visual.simulate_close());
        assert!(asks(window, cx));
        keys(window, key, cx);
        assert!(!asks(window, cx), "{key}");
    }
    // Tab goes to "Copy text", "Keep editing" and then "Discard".
    cx.update(|cx| close_window(window.into(), cx));
    assert!(asks(window, cx));
    keys(window, "tab", cx);
    keys(window, "enter", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("Keep me"));
    keys(window, "tab", cx);
    keys(window, "tab", cx);
    cx.simulate_keystrokes(window.into(), "enter");
    assert!(!still_open(window, cx));
}

#[gpui::test]
fn quitting_with_a_draft_asks_first(cx: &mut TestAppContext) {
    let window = open("Keep me", cx);
    cx.update(|cx| quit_unless_drafting(vec![window], quit, cx));
    assert!(asks(window, cx));
    assert_eq!(QUITS.get(), 0);
    keys(window, "escape", cx);
    assert!(still_open(window, cx));
}

gpui::actions!(quit_test, [Quit]);

thread_local! {
    static QUITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn quit(_: &App) {
    QUITS.set(QUITS.get() + 1);
}

/// The action runs while the window that has the keys updates.
#[gpui::test]
fn the_quit_key_in_a_window_asks_about_its_draft(cx: &mut TestAppContext) {
    for draft in ["Keep me", " "] {
        let window = open(draft, cx);
        cx.update(|cx| {
            cx.bind_keys([KeyBinding::new("ctrl-q", Quit, None)]);
            cx.on_action(move |_: &Quit, cx| quit_unless_drafting(vec![window], quit, cx));
        });
        QUITS.set(0);
        keys(window, "ctrl-q", cx);
        let written = !draft.trim().is_empty();
        assert_eq!(asks(window, cx), written, "{draft:?}");
        assert_eq!(QUITS.get(), usize::from(!written), "{draft:?}");
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
    }
}

#[gpui::test]
fn a_window_without_a_draft_closes_at_once(cx: &mut TestAppContext) {
    let window = open("  ", cx);
    cx.update(|cx| close_window(window.into(), cx));
    assert!(!still_open(window, cx));
}

#[gpui::test]
fn closing_right_after_the_first_letter_asks(cx: &mut TestAppContext) {
    cx.update(bind_text_field_keys);
    let window = open("", cx);
    window
        .update(cx, |viewer, _, cx| {
            viewer.state.open_comment();
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    // The letter and the close come in one step.
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.update(|window, cx| {
        let key = gpui::Keystroke::parse("a").unwrap();
        window.dispatch_keystroke(key.with_simulated_ime(), cx);
        close_window(window.window_handle(), cx);
    });
    assert!(asks(window, cx));
}

#[gpui::test]
fn one_quit_question_names_the_drafts_of_two_windows(cx: &mut TestAppContext) {
    let [first, second] = ["First draft", "Second draft"].map(|draft| open(draft, cx));
    cx.update(|cx| quit_unless_drafting(vec![first, second], quit, cx));
    assert!(asks(first, cx) && !asks(second, cx));
    let tree = first
        .update(cx, |viewer, _, _| {
            viewer.question.as_ref().unwrap().texts.clone()
        })
        .unwrap();
    assert_eq!(tree, ["First draft", "Second draft"]);
    let mut visual = VisualTestContext::from_window(first.into(), cx);
    visual.simulate_accessibility_activation();
    visual.run_until_parked();
    let tree = visual.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Quit and discard 2 comment drafts?"));
}

#[gpui::test]
fn the_question_does_not_call_a_thread_change_a_comment(cx: &mut TestAppContext) {
    let window = open("Keep me", cx);
    let change = "GitHub has yet to confirm this thread change.";
    window
        .update(cx, |viewer, _, cx| {
            crate::view::native_diff::tests::answer(&mut viewer.state, "h1", None);
            let thread = viewer.state.threads.rows[0].id.clone();
            let attempt = viewer.state.resolve_thread(thread).expect("a change");
            // Also while it is on its way, the draft was not sent.
            let loses = viewer.drafting(cx);
            assert_eq!((loses.uncertain, loses.other), (false, Some(change)));
            viewer.state.writes.uncertain(attempt.id);
            cx.notify();
        })
        .unwrap();
    cx.update(|cx| close_window(window.into(), cx));
    assert!(asks(window, cx));
    let detail = window
        .update(cx, |viewer, _, cx| {
            let loses = viewer.drafting(cx);
            (loses.uncertain, loses.other)
        })
        .unwrap();
    assert_eq!(detail, (false, Some(change)));
}
