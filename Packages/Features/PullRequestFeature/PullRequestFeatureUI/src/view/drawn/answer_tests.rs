//! Reply, Resolve and reactions in the drawn Conversation.
use super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::native_diff::tests::{answer, test_commands},
};
use gh_presentation::Link;
use gpui::{TestAppContext, px, size};

#[gpui::test]
fn the_drawn_conversation_offers_the_answers_github_allows(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let thread = &mut state.threads.rows[0];
    thread.is_resolved = false;
    thread.viewer_can_reply = Some(true);
    thread.viewer_can_resolve = Some(true);
    let comment = &mut state.activity.rows[0];
    comment.viewer_can_react = Some(true);
    comment.viewer_did_author = Some(true);
    comment.viewer_can_delete = Some(true);
    comment.kind = "IssueComment".into();
    comment.reaction_groups = Some(serde_json::json!([
        {"content": "THUMBS_UP", "reactors": {"totalCount": 2}, "viewerHasReacted": true},
        {"content": "EYES", "reactors": {"totalCount": 0}, "viewerHasReacted": false},
    ]));
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(2000.)));
    cx.simulate_accessibility_activation();
    let tree = |cx: &mut gpui::VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
        }
        cx.update(|window, _| window.debug_a11y_tree_json().unwrap())
    };
    let shown = tree(cx);
    for name in [
        "\"Reply",
        "Resolve conversation",
        "Remove Thumbs up reaction, 2",
        "Add reaction",
        "Comment actions",
    ] {
        assert!(shown.contains(name), "no {name}: {shown}");
    }
    assert!(!shown.contains("Eyes reaction"), "a group of nobody");

    viewer.update(cx, |viewer, cx| {
        let thread = &mut viewer.state.threads.rows[0];
        thread.viewer_can_reply = Some(false);
        thread.viewer_can_resolve = Some(false);
        viewer.state.activity.rows[0].viewer_can_react = Some(false);
        viewer.state.activity.rows[0].viewer_can_delete = Some(false);
        cx.notify();
    });
    let shown = tree(cx);
    let taken = ["Reply to ", "Resolve conversation", "Add reaction"];
    for name in taken {
        assert!(!shown.contains(name), "{name} without the right: {shown}");
    }
    // Every comment keeps the menu with its link.
    assert!(shown.contains("Comment actions"), "no link to copy");
    let menus = |viewer: &Viewer| {
        let answers = answers::answers(&viewer.state, viewer.host.writes, viewer.id);
        let id = &viewer.state.activity.rows[0].id;
        answers
            .menus
            .get(id)
            .map(|menu| (menu.url.clone(), menu.can_delete))
    };
    let url = Some("https://github.com/octo-labs/workbench/pull/42#issuecomment-1".to_owned());
    viewer.update(cx, |viewer, _| {
        viewer.state.activity.rows[0].url.clone_from(&url);
        assert_eq!(menus(viewer), Some((url.clone(), false)));
        viewer.state.activity.rows[0].viewer_can_delete = Some(true);
        assert_eq!(menus(viewer), Some((url, true)));
        viewer.state.activity.rows[0].url = None;
        assert_eq!(menus(viewer), Some((None, true)));
        viewer.state.activity.rows[0].viewer_can_delete = Some(false);
        assert_eq!(menus(viewer), None);
    });
}
