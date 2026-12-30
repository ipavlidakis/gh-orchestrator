//! The title dialog. Keys go through GPUI dispatch.

use super::*;
use crate::{commands::Commands, host::drawn_host, view::native_diff::tests::test_commands};
use gh_design_system::{GpuiControls, TextFieldPort, bind_text_field_keys};
use gh_presentation::{Link, Section};
use gpui::{KeyBinding, TestAppContext, WindowHandle};
use pull_request_feature_core::{fixture, review::Attempt};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

struct Shown(WindowHandle<Viewer>);

impl gpui::Global for Shown {}

#[gpui::test]
fn the_dialog_keeps_the_draft_until_github_has_the_title(cx: &mut TestAppContext) {
    let sent = Rc::new(RefCell::new(Vec::<Attempt>::new()));
    let log = sent.clone();
    cx.update(|cx| {
        bind_text_field_keys(cx);
        cx.bind_keys([KeyBinding::new("enter", RenameSubmit, Some(RENAME))]);
        cx.set_global(Commands {
            handle: |_, cx| Some(cx.global::<Shown>().0),
            rename: Rc::new(move |id, title, previous, cx| {
                crate::commands::update(id, cx, |view| {
                    log.borrow_mut()
                        .extend(view.state.edit_title(title, previous));
                    view.state.touch_comments();
                });
            }),
            native_host: drawn_host(),
            mount_text_field: |model, edited, window, cx| {
                // Later, as the app does: GPUI reports an edit from its input handler.
                let app = cx.to_async();
                let edited = Rc::new(edited);
                let edited = Box::new(move |value: String| {
                    let edited = edited.clone();
                    app.spawn(async move |cx| cx.update(|cx| edited(value, cx)))
                        .detach();
                });
                GpuiControls.mount_text_field(model, edited, window, cx)
            },
            ..test_commands()
        });
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    for _ in 0..8 {
        for read in state.drain() {
            let value = fixture::response(&read);
            state.complete(read, Ok(value));
        }
    }
    state.select_section(Section::Conversation);
    state.summary.as_mut().unwrap().viewer_can_update = Some(true);
    let window = cx.add_window(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.update(|cx| cx.set_global(Shown(window)));
    let view = window.root(cx).unwrap();
    let cx = gpui::VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    // Not from inside an update of the window, as the deferred link does.
    cx.cx.update(|cx| open(1, cx));
    cx.run_until_parked();

    cx.simulate_input(" again");
    // A title that changed on GitHub is named first, and the next Save replaces it.
    view.update(cx, |view, cx| {
        view.state.summary.as_mut().unwrap().title = "Theirs".into();
        view.state.touch_comments();
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(sent.borrow().is_empty());
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(
        tree.contains("The title changed on GitHub: Theirs"),
        "{tree}"
    );

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(sent.borrow().len(), 1);
    assert_eq!(sent.borrow()[0].operation().1["expectedTitle"], "Theirs");
    let title = sent.borrow()[0].operation().1["title"].clone();
    assert!(title.as_str().unwrap().ends_with(" again"));
    let attempt = sent.borrow()[0].clone();

    // A refusal leaves the dialog open with the draft, which can be sent again.
    view.update(cx, |view, cx| {
        view.state.writes.reject(attempt.id, "No.".into());
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.rename.is_some()));
    cx.simulate_keystrokes("shift-tab");
    cx.update(|_, cx| submit(1, cx));
    cx.run_until_parked();
    assert_eq!(sent.borrow().len(), 2);
    assert_eq!(sent.borrow()[1].operation().1["title"], title);

    let attempt = sent.borrow()[1].clone();
    let receipt = json!({"id":"PR_viewer_fixture","title":title,
        "body":attempt.operation().1["body"],"bodyHTML":""});
    view.update(cx, |view, cx| {
        let outcome = attempt.outcome(receipt).expect("a receipt");
        view.state.apply_review_receipt(&attempt, outcome);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.rename.is_none()));
}
