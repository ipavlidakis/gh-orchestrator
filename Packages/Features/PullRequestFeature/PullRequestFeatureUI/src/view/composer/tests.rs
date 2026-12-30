//! The sheet that Linux and Windows draw. Keys go through GPUI dispatch.

use super::*;
use crate::{commands::Commands, host::drawn_host, view::native_diff::tests::test_commands};
use gh_design_system::{GpuiMenus, MenuPort, Press, bind_menu_keys, bind_text_field_keys};
use gh_presentation::{Link, Section};
use gpui::{KeyBinding, TestAppContext, VisualTestContext, WindowHandle};
use pull_request_feature_core::{
    fixture,
    review::{Attempt, Phase},
};
use std::{cell::RefCell, rc::Rc};

const SUBMIT: &str = if cfg!(target_os = "macos") {
    "cmd-enter"
} else {
    "ctrl-enter"
};

mod files;
mod lines;
mod merge;
mod review;
mod toolbar;

struct Shown(WindowHandle<Viewer>);

impl gpui::Global for Shown {}

struct Test<'a> {
    view: Entity<Viewer>,
    /// The changes that the sheet asked the composition to send.
    sent: Rc<RefCell<Vec<Attempt>>>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Test<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        let sent = Rc::new(RefCell::new(Vec::new()));
        let log = sent.clone();
        cx.update(|cx| {
            bind_text_field_keys(cx);
            cx.bind_keys([
                KeyBinding::new("tab", Tab, None),
                KeyBinding::new("shift-tab", BackTab, None),
                KeyBinding::new("enter", Press, None),
                KeyBinding::new("escape", SheetCancel, Some(SHEET)),
                KeyBinding::new(SUBMIT, SheetSubmit, Some(SHEET)),
            ]);
            bind_menu_keys(cx);
            cx.set_global(Commands {
                handle: |_, cx| Some(cx.global::<Shown>().0),
                // What the composition does with each action.
                sheet_action: Rc::new(move |id, generation, value, cx| {
                    crate::commands::update(id, cx, |view| {
                        let state = &mut view.state;
                        if state.writes.composer_epoch != generation {
                            return;
                        }
                        match value["kind"].as_str().unwrap() {
                            "edit" => state
                                .writes
                                .edit_body(value["body"].as_str().unwrap().into()),
                            "submit" => log.borrow_mut().extend(state.submit_review_draft()),
                            "dismiss" => state.writes.dismiss(),
                            "add-annotation" => state.add_review_annotation(),
                            "remove-annotation" => {
                                let id = value["id"].as_str().unwrap().parse().unwrap();
                                state.remove_review_annotation(id);
                            }
                            "check" => log.borrow_mut().extend(state.writes.check()),
                            "event" => {
                                state.writes.formal.event =
                                    serde_json::from_value(value["event"].clone()).unwrap();
                            }
                            "discard" => {
                                state.discard_review();
                            }
                            "use-revision" => {
                                state.writes.formal.revision = state.review_revision();
                            }
                            _ => {}
                        }
                    });
                }),
                show_menu: |model, anchor, window, done, cx| {
                    let later = cx.to_async();
                    let done = move |choice| {
                        later
                            .spawn(async move |cx| cx.update(|cx| done(choice, cx)))
                            .detach();
                    };
                    GpuiMenus.show_menu(model, anchor, window, cx, Box::new(done));
                },
                native_host: drawn_host(),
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
        let window = cx.add_window(|_, cx| {
            let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
            Viewer::new(1, state, focus, document, footer, drawn_host())
        });
        cx.update(|cx| cx.set_global(Shown(window)));
        let view = window.root(cx).unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(gpui::size(px(1_180.), px(900.)));
        cx.simulate_accessibility_activation();
        Self { view, sent, cx }
    }

    fn open(&mut self) {
        self.view.update(self.cx, |view, cx| {
            view.state.open_comment();
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn type_text(&mut self, text: &str) {
        self.cx.simulate_input(text);
        self.cx.run_until_parked();
    }

    fn change(&mut self, change: impl FnOnce(&mut State)) {
        self.view.update(self.cx, |view, cx| {
            change(&mut view.state);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn draft(&mut self) -> String {
        self.view.read_with(self.cx, |view, _| {
            view.state.writes.body(&Target::Comment).to_owned()
        })
    }

    fn open_sheet(&mut self) -> bool {
        self.view.read_with(self.cx, |view, _| view.sheet.is_some())
    }

    fn tree(&mut self) -> String {
        self.cx
            .update(|window, _| window.debug_a11y_tree_json().unwrap())
    }

    /// Whether the keys are in the sheet, and in its text.
    fn focus(&mut self) -> (bool, bool) {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            let sheet = view.read(cx).sheet.as_ref().unwrap();
            (
                sheet.focus.contains_focused(window, cx),
                sheet.field.focus_handle(cx).is_focused(window),
            )
        })
    }
}

#[gpui::test]
fn one_submit_key_sends_one_comment(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    assert!(test.tree().contains("Add a comment…"));
    test.open();
    test.type_text("Looks good");
    assert_eq!(test.draft(), "Looks good");
    test.keys(SUBMIT);
    test.keys(SUBMIT);
    assert_eq!(test.sent.borrow().len(), 1);
    assert_eq!(test.sent.borrow()[0].operation().0, "addComment");
    assert!(test.open_sheet());
}

#[gpui::test]
fn escape_keeps_the_draft_and_failures_keep_the_text(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.open();
    test.type_text("Keep me");
    test.keys("escape");
    assert!(!test.open_sheet());
    test.open();
    assert_eq!(test.draft(), "Keep me");

    test.keys(SUBMIT);
    let id = test.sent.borrow()[0].id;
    test.change(|state| state.writes.reject(id, "You cannot comment here.".into()));
    assert!(test.open_sheet());
    assert_eq!(test.draft(), "Keep me");
    assert!(test.tree().contains("You cannot comment here."));

    test.keys(SUBMIT);
    let id = test.sent.borrow()[1].id;
    test.change(|state| state.writes.uncertain(id));
    let tree = test.tree();
    assert!(tree.contains("GitHub may have posted this comment."));
    assert!(tree.contains("Check on GitHub…"));
    assert_eq!(test.draft(), "Keep me");
    // "Close", then "Check on GitHub…". The check asks about the change that was sent.
    test.keys("tab tab enter");
    assert_eq!(test.sent.borrow().len(), 3);
    assert_eq!(test.sent.borrow()[2].id, id);
    assert!(test.view.read_with(test.cx, |view, _| {
        view.state.writes.phase() == Some(Phase::Checking)
    }));
    // The question does not say that this comment was not sent.
    test.cx
        .update(|window, cx| crate::view::close::close_window(window.window_handle(), cx));
    test.cx.run_until_parked();
    assert!(
        test.tree()
            .contains("GitHub may not have received your comment.")
    );
}

#[gpui::test]
fn tab_stays_in_the_sheet_and_its_controls_have_names(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.open();
    test.type_text("Text");
    assert_eq!(test.focus(), (true, true));
    // Text, Cancel, Comment, and the text again.
    for text_has_keys in [false, false, true] {
        test.keys("tab");
        assert_eq!(test.focus(), (true, text_has_keys));
    }
    for text_has_keys in [false, false, true] {
        test.keys("shift-tab");
        assert_eq!(test.focus(), (true, text_has_keys));
    }
    let tree = test.tree();
    for name in ["Add a comment", "Cancel", "Comment", "Markdown supported"] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    // Cancel by key.
    test.keys("tab");
    test.keys("enter");
    assert!(!test.open_sheet());
}

#[gpui::test]
fn a_locked_conversation_says_why_in_place_of_the_entry(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.change(|state| state.summary.as_mut().unwrap().locked = Some(true));
    let tree = test.tree();
    assert!(!tree.contains("Add a comment…"));
    assert!(tree.contains("This conversation is locked."));
}

/// Presses the keys before anything that the editor spawned can run.
fn press_at_once(test: &mut Test, keys: &[&'static str]) {
    test.cx.update(|window, cx| {
        for key in keys {
            let stroke = gpui::Keystroke::parse(key).unwrap();
            window.dispatch_keystroke(stroke.with_simulated_ime(), cx);
        }
    });
    test.cx.run_until_parked();
}

#[gpui::test]
fn submit_and_escape_take_the_last_letter(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.open();
    press_at_once(&mut test, &["a", "b", "c", "escape"]);
    assert_eq!(test.draft(), "abc");
    test.open();
    press_at_once(&mut test, &["d", "e", SUBMIT]);
    assert_eq!(test.sent.borrow()[0].operation().1["body"], "abcde");
}
