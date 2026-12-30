use super::super::participants::request_change;
use super::*;
use crate::commands::Commands;
use crate::host::drawn_host;
use crate::review::LifecycleChange;
use crate::view::composer::{SHEET, SheetCancel};
use crate::view::native_diff::tests::{answer, test_commands};
use gh_design_system::{Press, Tab};
use gh_presentation::Link;
use gpui::{KeyBinding, TestAppContext, VisualTestContext, WindowHandle};
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    static SENT: RefCell<Vec<LifecycleChange>> = const { RefCell::new(Vec::new()) };
}

fn open(cx: &mut TestAppContext) -> WindowHandle<Viewer> {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            handle: |_, cx| cx.windows()[0].downcast(),
            change_lifecycle: Rc::new(|_, change, _| SENT.with_borrow_mut(|all| all.push(change))),
            ..test_commands()
        });
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("enter", Press, None),
            KeyBinding::new("escape", SheetCancel, Some(SHEET)),
        ]);
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_can_close = Some(true);
    summary.viewer_can_reopen = Some(true);
    summary.viewer_can_update = Some(true);
    summary.is_archived = Some(false);
    summary.locked = Some(false);
    summary.repository =
        Some(serde_json::from_value(serde_json::json!({"viewerPermission": "WRITE"})).unwrap());
    let window = cx.add_window(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.run_until_parked();
    window
}

fn ask(change: LifecycleChange, cx: &mut TestAppContext) {
    cx.update(|cx| request_change(1, change, cx));
    cx.run_until_parked();
}

fn keys(window: WindowHandle<Viewer>, keys: &str, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(window.into(), keys);
    cx.run_until_parked();
}

fn asks(window: WindowHandle<Viewer>, cx: &mut TestAppContext) -> bool {
    window
        .update(cx, |viewer, _, _| viewer.delete_question.is_some())
        .unwrap()
}

fn sent() -> Vec<LifecycleChange> {
    SENT.take()
}

#[gpui::test]
fn close_and_archive_ask_and_the_other_changes_do_not(cx: &mut TestAppContext) {
    let window = open(cx);
    for change in LifecycleChange::ALL {
        ask(change, cx);
        let asked = matches!(change, LifecycleChange::Close | LifecycleChange::Archive);
        assert_eq!(asks(window, cx), asked, "{change:?}");
        if asked {
            assert_eq!(sent(), [], "{change:?}");
            keys(window, "escape", cx);
        } else {
            assert_eq!(sent(), [change]);
        }
    }
}

#[gpui::test]
fn return_and_escape_say_no_and_yes_sends_once(cx: &mut TestAppContext) {
    let window = open(cx);
    for key in ["enter", "escape"] {
        ask(LifecycleChange::Close, cx);
        keys(window, key, cx);
        assert!(!asks(window, cx), "{key}");
        assert_eq!(sent(), [], "{key}");
    }
    // "Cancel", then the change. The second Return finds no question.
    ask(LifecycleChange::Close, cx);
    keys(window, "tab tab enter enter", cx);
    assert!(!asks(window, cx));
    assert_eq!(sent(), [LifecycleChange::Close]);
}

#[gpui::test]
fn a_question_goes_away_when_its_change_does(cx: &mut TestAppContext) {
    let window = open(cx);
    ask(LifecycleChange::Close, cx);
    window
        .update(cx, |viewer, _, cx| {
            viewer.state.summary.as_mut().unwrap().state = "MERGED".into();
            cx.notify();
        })
        .unwrap();
    cx.run_until_parked();
    assert!(!asks(window, cx));
    assert_eq!(sent(), []);
}

/// Goes with Tab to the control with this name and presses it. A control that is
/// off may have no stop: then nothing is pressed.
fn press(window: WindowHandle<Viewer>, name: &str, cx: &mut TestAppContext) -> bool {
    for _ in 0..60 {
        keys(window, "tab", cx);
        let tree = VisualTestContext::from_window(window.into(), cx)
            .update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let focused = tree["gpui_focus"].as_str().unwrap_or_default();
        if tree["nodes"][focused]["aria"]["label"] == name {
            keys(window, "enter", cx);
            return true;
        }
    }
    false
}

#[gpui::test]
fn no_control_makes_a_change_while_one_is_uncertain(cx: &mut TestAppContext) {
    use LifecycleChange::{ConvertToDraft, Lock};
    let window = open(cx);
    VisualTestContext::from_window(window.into(), cx).simulate_accessibility_activation();
    let show = |section, cx: &mut TestAppContext| {
        window
            .update(cx, |viewer, window, cx| {
                viewer.state.select_section(section);
                viewer.focus(window, cx);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
    };
    // The merge card has the stage, and the side column has the lock.
    let places = [
        (Section::Merge, ConvertToDraft),
        (Section::Conversation, Lock),
    ];
    for (section, change) in places {
        show(section, cx);
        assert!(press(window, change.title(), cx), "{change:?}");
        assert_eq!(sent(), [change]);
    }
    window
        .update(cx, |viewer, _, cx| {
            let attempt = viewer.state.change_lifecycle(Lock);
            viewer.state.writes.uncertain(attempt.unwrap().id);
            cx.notify();
        })
        .unwrap();
    for (section, change) in places {
        show(section, cx);
        press(window, change.title(), cx);
        assert_eq!(sent(), [], "{change:?}");
    }
}

thread_local! {
    static DELETED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[gpui::test]
fn a_system_with_an_alert_deletes_only_after_its_yes(cx: &mut TestAppContext) {
    let window = open(cx);
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: crate::host::NativeHost {
                drawn: false,
                ..drawn_host()
            },
            handle: |_, cx| cx.windows()[0].downcast(),
            delete_comment: Rc::new(|_, comment, _| {
                DELETED.with_borrow_mut(|all| all.push(comment.to_owned()))
            }),
            ..test_commands()
        });
    });
    for (answer, deleted) in [("Cancel", 0), ("Delete", 1)] {
        cx.update(|cx| request(1, "comment-1".into(), cx));
        cx.run_until_parked();
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
        DELETED.with_borrow(|all| assert_eq!(all.len(), deleted));
    }
    // The alert of the system asked: no drawn question is open.
    assert!(
        window
            .update(cx, |viewer, _, _| viewer.delete_question.is_none())
            .unwrap()
    );
}
