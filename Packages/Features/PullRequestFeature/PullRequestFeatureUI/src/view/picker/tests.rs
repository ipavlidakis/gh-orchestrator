//! The reviewer picker with the field that GPUI draws, as on Linux and Windows.
//! Keys go through GPUI dispatch. There is no screen and no native view.
mod drawn;

use super::*;
use crate::{commands::Commands, view::native_diff::tests::test_commands};
use gh_design_system::{GpuiControls, TextFieldPort, bind_text_field_keys};
use gh_presentation::Link;
use gpui::{ClipboardItem, Entity, KeyBinding, TestAppContext, VisualTestContext, WindowHandle};
use pull_request_feature_core::fixture;
use serde_json::json;
use std::{cell::Cell, rc::Rc};

struct Shown(WindowHandle<Viewer>);

impl gpui::Global for Shown {}

/// What the composition binds for the picker, with Ctrl in place of Command.
fn bind(cx: &mut App) {
    bind_text_field_keys(cx);
    cx.bind_keys([
        KeyBinding::new("escape", PickerCancel, Some(PICKER)),
        KeyBinding::new("ctrl-enter", PickerApply, Some(PICKER)),
        KeyBinding::new("up", PickerUp, Some(PICKER_RESULTS)),
        KeyBinding::new("down", PickerDown, Some(PICKER_RESULTS)),
        KeyBinding::new("enter", PickerToggle, Some(PICKER_RESULTS)),
    ]);
}

fn answer(state: &mut State) {
    for _ in 0..8 {
        for read in state.drain() {
            let value = fixture::response(&read);
            state.complete(read, Ok(value));
        }
    }
}

struct Test<'a> {
    view: Entity<Viewer>,
    applied: Rc<Cell<usize>>,
    cx: &'a mut VisualTestContext,
}

impl<'a> Test<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        let applied = Rc::new(Cell::new(0));
        let count = applied.clone();
        cx.update(|cx| {
            bind(cx);
            cx.set_global(Commands {
                handle: |_, cx| Some(cx.global::<Shown>().0),
                submit_picker: Rc::new(move |_, _| count.set(count.get() + 1)),
                mount_text_field: |model, edited, window, cx| {
                    let (edited, app) = (Rc::new(edited), cx.to_async());
                    let edited = Box::new(move |value: String| {
                        let edited = edited.clone();
                        app.update(|cx| edited(value, cx));
                    });
                    GpuiControls.mount_text_field(model, edited, window, cx)
                },
                ..test_commands()
            });
        });
        let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
        let mut state = State::new(link);
        answer(&mut state);
        // The role that may request reviewers.
        let summary = state.summary.as_mut().unwrap();
        summary.repository = serde_json::from_value(json!({"viewerPermission":"TRIAGE"})).ok();
        let host = test_commands().native_host;
        let window = cx.add_window(|_, cx| {
            let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
            Viewer::new(1, state, focus, document, footer, host)
        });
        cx.update(|cx| cx.set_global(Shown(window)));
        let view = window.root(cx).unwrap();
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.simulate_resize(gpui::size(px(1_180.), px(900.)));
        let mut test = Self { view, applied, cx };
        test.open();
        test
    }

    fn open(&mut self) {
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.show_picker(Field::Reviewers, None, None, window, cx);
                answer(&mut view.state);
                cx.notify();
            });
        });
        self.cx.run_until_parked();
        // `show_picker` focuses the field on the next frame. A test window has
        // no frames, so focus it the same way here.
        let view = self.view.clone();
        self.cx.update(|window, cx| {
            let field = view.read(cx).picker.field.as_ref().unwrap();
            window.focus(&field.focus_handle(), cx);
        });
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn picker<T>(&mut self, read: impl FnOnce(&crate::picker::Picker) -> T) -> Option<T> {
        self.view.read_with(self.cx, |view, _| {
            view.state.picker.as_ref().filter(|p| p.open).map(read)
        })
    }

    fn highlighted(&mut self) -> usize {
        self.picker(|picker| picker.highlighted()).unwrap()
    }

    /// The query after the delay that follows typing.
    fn query(&mut self) -> String {
        self.cx.executor().advance_clock(SEARCH_DELAY);
        self.cx.run_until_parked();
        self.picker(|picker| picker.query().to_owned()).unwrap()
    }

    fn clipboard(&mut self) -> String {
        self.cx.read_from_clipboard().unwrap().text().unwrap()
    }
}

#[gpui::test]
fn the_picker_keys_arrive_while_the_field_has_the_focus(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.keys("down down up");
    assert_eq!(test.highlighted(), 1);
    // Enter toggles the highlighted choice. A locked choice stays, so take the next.
    test.keys("down");
    let changes = |picker: &crate::picker::Picker| {
        let difference = picker.difference();
        difference.added.len() + difference.removed.len()
    };
    assert_eq!(test.picker(changes), Some(0));
    test.keys("enter");
    assert_eq!(test.picker(changes), Some(1));
    test.keys("ctrl-enter");
    assert_eq!(test.applied.get(), 1);
    test.keys("escape");
    assert_eq!(test.picker(changes), None);
}

#[gpui::test]
fn the_field_edits_and_reports_its_value(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.cx.simulate_input("one two");
    assert_eq!(test.query(), "one two");
    test.keys("ctrl-backspace");
    assert_eq!(test.query(), "one ");
    test.keys("ctrl-z");
    assert_eq!(test.query(), "one two");
    test.keys("ctrl-a ctrl-c");
    assert_eq!(test.clipboard(), "one two");
    test.keys("end shift-left shift-left ctrl-x");
    assert_eq!(
        (test.clipboard().as_str(), test.query().as_str()),
        ("wo", "one t")
    );
    test.cx
        .write_to_clipboard(ClipboardItem::new_string("a\nb".into()));
    test.keys("home ctrl-v");
    assert_eq!(test.query(), "a bone t");
}
