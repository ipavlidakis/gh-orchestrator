//! A picker of the drawn viewer, from its gear to the one change that it sends.

use super::*;
use crate::{
    host::drawn_host, review::Attempt, review::Field, view::drawn::tests::pickers::triaged,
    view::native_diff::tests::answer,
};
use gh_design_system::{Press, Tab};
use std::{cell::RefCell, time::Duration};

fn tree(cx: &mut VisualTestContext) -> serde_json::Value {
    cx.run_until_parked();
    let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    serde_json::from_str(&json).unwrap()
}

/// The label of the node that has the keyboard.
fn focused(cx: &mut VisualTestContext) -> Option<String> {
    let tree = tree(cx);
    let id = tree["gpui_focus"].as_str()?;
    Some(tree["nodes"][id]["aria"]["label"].as_str()?.to_owned())
}

#[gpui::test]
fn a_gear_opens_a_picker_that_sends_one_change_from_the_keyboard(cx: &mut TestAppContext) {
    let sent = Rc::new(RefCell::new(Vec::<Attempt>::new()));
    let log = sent.clone();
    cx.update(|cx| {
        bind(cx);
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("enter", Press, None),
            // Again, so that the search field wins over `Press`.
            KeyBinding::new("enter", PickerToggle, Some(PICKER_RESULTS)),
        ]);
        cx.set_global(Commands {
            native_host: drawn_host(),
            handle: |_, cx| Some(cx.global::<Shown>().0),
            mount_text_field: |model, edited, window, cx| {
                let (edited, app) = (Rc::new(edited), cx.to_async());
                let edited = Box::new(move |value: String| {
                    let edited = edited.clone();
                    app.update(|cx| edited(value, cx));
                });
                GpuiControls.mount_text_field(model, edited, window, cx)
            },
            submit_picker: Rc::new(move |_, cx| {
                let window = cx.global::<Shown>().0;
                let log = log.clone();
                window
                    .update(cx, |view, _, _| {
                        log.borrow_mut().extend(view.state.submit_picker());
                    })
                    .unwrap();
            }),
            ..test_commands()
        });
    });
    let state = triaged();
    let window = cx.add_window(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.update(|cx| cx.set_global(Shown(window)));
    let view = window.root(cx).unwrap();
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.simulate_resize(gpui::size(gpui::px(1180.), gpui::px(2000.)));
    cx.simulate_accessibility_activation();
    view.update_in(cx, |view, window, cx| view.focus(window, cx));

    let gear = Some("Edit labels".to_owned());
    for _ in 0..200 {
        if focused(cx) == gear {
            break;
        }
        cx.simulate_keystrokes("tab");
    }
    assert_eq!(focused(cx), gear);

    // Opens the picker, reads its choices and, as the next frame does, focuses the field.
    let open = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |view, window, cx| {
            answer(&mut view.state, "h1", None);
            let field = view.picker.field.as_ref().expect("the search field");
            window.focus(&field.focus_handle(), cx);
            cx.notify();
        });
        cx.run_until_parked();
    };
    let chosen = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            view.state.picker.as_ref().unwrap().difference().added
        })
    };
    let rows = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| {
            let picker = view.state.picker.as_ref().unwrap();
            let rows = picker.rows().into_iter().map(|row| row.id.clone());
            rows.collect::<Vec<_>>()
        })
    };
    open(cx);
    let all = rows(cx);
    cx.simulate_input("o");
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        answer(&mut view.state, "h1", None);
        cx.notify();
    });
    cx.run_until_parked();
    let found = rows(cx);
    assert!(found.len() > 1 && found.len() < all.len(), "{found:?}");
    cx.simulate_keystrokes("down enter");
    assert_eq!(chosen(cx), [found[1].clone()]);

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(focused(cx), gear);
    assert!(sent.borrow().is_empty(), "Escape sends nothing");

    open(cx);
    cx.simulate_keystrokes("down enter");
    let labels = chosen(cx);
    assert_eq!(labels.len(), 1);
    cx.simulate_keystrokes("ctrl-enter ctrl-enter");
    cx.run_until_parked();
    assert_eq!(sent.borrow().len(), 1, "one action, one change");
    let attempt = sent.borrow()[0].clone();
    let (operation, arguments, _) = attempt.operation();
    assert_eq!(operation, "setLabels");
    assert_eq!(arguments["ids"], json!(labels));

    // GitHub refuses it: the picker opens again with the same selection.
    view.update(cx, |view, cx| {
        view.state
            .writes
            .reject(attempt.id, "GitHub denied it.".into());
        cx.notify();
    });
    cx.run_until_parked();
    view.update(cx, |view, _| {
        assert!(view.state.open_picker(Field::Labels, None));
        let picker = view.state.picker.as_ref().unwrap();
        assert_eq!(picker.difference().added, labels);
    });
}
