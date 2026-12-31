//! The status card of the drawn Conversation: its action and its merge methods.

use super::*;
use crate::review::{LifecycleChange, MergeMethod};

thread_local! {
    static SENT: std::cell::Cell<Option<LifecycleChange>> = const { std::cell::Cell::new(None) };
    static MENU: std::cell::RefCell<Vec<(String, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[gpui::test]
fn the_status_card_merges_and_chooses_the_method(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            handle: |_, cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|window| window.downcast())
            },
            show_menu: |model, _, _, complete, cx| {
                let items = model.entries.iter().filter_map(|entry| match entry {
                    gh_presentation::menu::MenuEntry::Item(item) => {
                        Some((item.title.clone(), item.checked))
                    }
                    _ => None,
                });
                MENU.set(items.collect());
                // A menu of the system answers later.
                cx.defer(move |cx| complete(Some(MergeMethod::Merge.title().into()), cx));
            },
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let summary = state.summary.as_mut().unwrap();
    summary.mergeable = "MERGEABLE".into();
    summary.merge_state_status = Some("CLEAN".into());
    summary.repository = Some(
        serde_json::from_value(serde_json::json!({
            "viewerPermission": "WRITE", "squashMergeAllowed": true,
            "mergeCommitAllowed": true, "rebaseMergeAllowed": false,
            "autoMergeAllowed": false,
        }))
        .unwrap(),
    );
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("Choose merge method"), "{tree}");
    let view = viewer.read_with(cx, |viewer, _| {
        viewer.conversation_view.as_ref().unwrap().1.clone()
    });
    let methods = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |view, cx| view.follow_key(0, "methods:", window, cx))
        });
        cx.run_until_parked();
    };
    methods(cx);
    let titles: Vec<_> = MENU.take().into_iter().map(|item| item.0).collect();
    assert_eq!(titles.len(), 2, "{titles:?}");
    viewer.read_with(cx, |viewer, _| {
        assert_eq!(viewer.merge.method, Some(MergeMethod::Merge));
        // The choice alone asks GitHub nothing.
        assert!(viewer.state.writes.composer.is_none());
    });
}

#[gpui::test]
fn a_draft_with_conflicts_has_two_buttons(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            handle: |_, cx| {
                cx.windows()
                    .into_iter()
                    .find_map(|window| window.downcast())
            },
            change_lifecycle: std::rc::Rc::new(|_, change, _| SENT.set(Some(change))),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let summary = state.summary.as_mut().unwrap();
    summary.mergeable = "CONFLICTING".into();
    summary.is_draft = true;
    summary.viewer_did_author = Some(true);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    // The narrowest window of the viewer.
    cx.simulate_resize(size(px(860.), px(600.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    for name in ["Resolve conflicts", "Ready for review"] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    let view = viewer.read_with(cx, |viewer, _| {
        viewer.conversation_view.as_ref().unwrap().1.clone()
    });
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.follow_key(0, "action:Ready for review", window, cx)
        })
    });
    cx.run_until_parked();
    assert_eq!(SENT.take(), Some(LifecycleChange::ReadyForReview));
}
