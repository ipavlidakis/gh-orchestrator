use super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::{PickerCancel, native_diff::tests::test_commands},
};
use gpui::{Modifiers, TestAppContext, point, px};
use std::rc::Rc;

#[gpui::test]
fn escape_closes_a_picker_that_a_click_opened(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let source = Source {
        id: "a".into(),
        author: "a".into(),
        markdown: "text".into(),
        ..Default::default()
    };
    let (view, cx) = cx.add_window_view(|_, cx| {
        let menu = crate::commands::commands(cx).show_menu;
        ConversationView::new(&[source], Rc::new(|_, _| {}), menu, cx)
    });
    let comments = [(
        "a".to_owned(),
        Reactions {
            can_react: true,
            ..Default::default()
        },
    )];
    let answers = Answers {
        idle: true,
        comments: comments.into(),
        ..Default::default()
    };
    view.update(cx, |view, cx| view.set_answers(Rc::new(answers), cx));
    cx.run_until_parked();
    // As the click on "Add reaction" does.
    view.update_in(cx, |view, window, cx| view.toggle_picker("a", window, cx));
    cx.run_until_parked();
    cx.dispatch_action(PickerCancel);
    view.update_in(cx, |view, window, _| {
        assert_eq!(view.picker, None, "Escape left the picker open");
        assert!(view.picker_focus.is_focused(window), "the focus got lost");
    });
    view.update_in(cx, |view, window, cx| view.toggle_picker("a", window, cx));
    cx.run_until_parked();
    cx.simulate_click(point(px(1000.), px(700.)), Modifiers::default());
    view.update(cx, |view, _| {
        assert_eq!(view.picker, None, "a click outside left the picker open");
    });
}
