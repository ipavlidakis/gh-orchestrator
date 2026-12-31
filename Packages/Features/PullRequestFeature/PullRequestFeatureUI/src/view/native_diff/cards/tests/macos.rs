//! The drawn cards with a host as macOS has it: native sheets and alerts, not drawn ones.
use super::super::*;
use crate::view::Viewer;
use crate::view::native_diff::tests::{answer, test_commands};
use crate::{commands::Commands, review::Target};
use gh_design_system::{Press, Tab};
use gh_presentation::{Link, menu::MenuEntry};
use gpui::{KeyBinding, TestAppContext, VisualTestContext, size};
use std::{cell::RefCell, rc::Rc};

const BODY: &str = "<p>A finding.</p><details><summary>Evidence</summary><ul><li>first item</li></ul></details><!-- hidden note -->";
const URL: &str = "https://github.com/octo-labs/workbench/pull/42#discussion_r1";
const LINK: &str = "https://github.com/octo-labs/workbench/pull/7";

thread_local! {
    /// What the card asked of the app, in order.
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(entry: String) {
    LOG.with_borrow_mut(|all| all.push(entry));
}

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Viewer>, &mut VisualTestContext) {
    let mut host = test_commands().native_host;
    assert!(!host.drawn);
    host.load_avatar = |_, address| log(format!("avatar {address}"));
    host.ask_delete = |_, comment| log(format!("ask {comment}"));
    host.comment_html = |body| format!("<p><strong>{}</strong></p>", body.trim_matches('*'));
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: host,
            handle: |_, cx| cx.windows()[0].downcast(),
            open_browser: Rc::new(|url, _| log(format!("browser {url}"))),
            open_link: Rc::new(|url, _| log(format!("app {url}"))),
            resolve_thread: Rc::new(|_, _, _| log("resolve".into())),
            show_menu: |menu, _, _, _, _| {
                let ids = menu.entries.iter().filter_map(|entry| match entry {
                    MenuEntry::Item(item) => Some(item.id.as_str()),
                    _ => None,
                });
                log(format!("menu {}", ids.collect::<Vec<_>>().join(" ")));
            },
            ..test_commands()
        });
        cx.bind_keys([
            KeyBinding::new("tab", Tab, None),
            KeyBinding::new("enter", Press, None),
        ]);
    });
    let link = "https://github.com/octo-labs/workbench/pull/42/files";
    let mut state = State::new(Link::parse(link).unwrap());
    let patch = (
        "Sources/Branches.swift",
        format!("@@ -1,80 +1,80 @@{}", "\n a".repeat(80)),
    );
    answer(&mut state, "h1", Some(&[patch]));
    state.file_threads.rows.truncate(1);
    let thread = &mut state.file_threads.rows[0];
    thread.is_resolved = false;
    thread.viewer_can_reply = Some(true);
    thread.viewer_can_resolve = Some(true);
    let id = thread.id.clone();
    let list = state.file_replies.get_mut(&id).unwrap();
    list.rows.truncate(1);
    let comment = &mut list.rows[0];
    comment.body_html = Some(format!("{BODY}<p><a href=\"{LINK}\">other</a></p>"));
    comment.url = URL.into();
    comment.viewer_did_author = Some(false);
    comment.viewer_can_delete = Some(false);
    list.paging.next = Some("more".into());
    state.touch_comments();
    let (viewer, cx) = cx.add_window_view(move |_, cx| {
        let [focus, footer] = [cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, footer, host)
    });
    cx.simulate_resize(size(px(1180.), px(1000.)));
    cx.simulate_accessibility_activation();
    viewer.update_in(cx, |viewer, window, cx| viewer.focus(window, cx));
    cx.run_until_parked();
    LOG.take();
    (viewer, cx)
}

fn tree(cx: &mut VisualTestContext) -> serde_json::Value {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| window.simulate_next_frame(cx));
    }
    let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    serde_json::from_str(&json).unwrap()
}

/// Clicks the start of a text of the card that begins with these words.
fn click(viewer: &gpui::Entity<Viewer>, cx: &mut VisualTestContext, words: &str) {
    tree(cx);
    let at = viewer.update(cx, |viewer, cx| {
        let diff = viewer.native_diff.clone().unwrap();
        let thread = &viewer.state.file_threads.rows[0].id;
        let body = diff.read(cx).cards.drawn.bodies.get(thread).unwrap();
        let places = body.read(cx).text_places();
        let (_, _, [x, y, _, height]) = places
            .into_iter()
            .find(|(_, text, _)| text.starts_with(words))
            .unwrap();
        gpui::point(gpui::px(x + 4.), gpui::px(y + height / 2.))
    });
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.run_until_parked();
}

/// Goes with Tab to the control with this name and presses Return.
fn press(cx: &mut VisualTestContext, name: &str) {
    for _ in 0..60 {
        cx.simulate_keystrokes("tab");
        let tree = tree(cx);
        let focused = tree["gpui_focus"].as_str().unwrap_or_default();
        let label = tree["nodes"][focused]["aria"]["label"].as_str();
        if label.is_some_and(|label| label.starts_with(name)) {
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            return;
        }
    }
    panic!("no stop named {name}: {}", tree(cx));
}

fn texts(viewer: &gpui::Entity<Viewer>, cx: &mut VisualTestContext) -> String {
    tree(cx);
    viewer.update(cx, |viewer, cx| {
        let diff = viewer.native_diff.clone().unwrap();
        let diff = diff.read(cx);
        let thread = &viewer.state.file_threads.rows[0].id;
        let body = diff.cards.drawn.bodies.get(thread).unwrap();
        let places = body.read(cx).text_places();
        places.into_iter().map(|(_, text, _)| text + "\n").collect()
    })
}

#[gpui::test]
fn a_card_of_macos_draws_the_comment_formatted(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    let closed = texts(&viewer, cx);
    assert!(
        closed.contains("A finding.") && closed.contains("Evidence"),
        "{closed}"
    );
    assert!(!closed.contains("first item"), "closed details: {closed}");
    click(&viewer, cx, "Evidence");
    let open = texts(&viewer, cx);
    assert!(open.contains("first item"), "{open}");
    for raw in ["<", "hidden note", "- first"] {
        assert!(!open.contains(raw), "{raw}: {open}");
    }
}

#[gpui::test]
fn a_card_of_macos_keeps_every_action(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    // A comment that the person cannot delete still has its link.
    press(cx, "Comment actions");
    assert_eq!(LOG.take(), ["menu copy"]);
    press(cx, "Open comment on GitHub");
    assert_eq!(LOG.take(), [format!("browser {URL}")]);
    // A link of a comment goes to the browser, also one that the app could show.
    click(&viewer, cx, "other");
    assert_eq!(LOG.take(), [format!("browser {LINK}")]);
    press(cx, "Resolve conversation");
    assert_eq!(LOG.take(), ["resolve"]);
    press(cx, "Load more replies");
    viewer.update(cx, |viewer, _| {
        let thread = viewer.state.file_threads.rows[0].id.clone();
        let resource = pull_request_feature_core::state::Resource::FileReplies(thread);
        assert!(viewer.state.loading(&resource));
    });
    // The draft opens in the state; macOS shows its own sheet for it.
    press(cx, "Reply");
    viewer.update(cx, |viewer, _| {
        assert!(matches!(
            viewer.state.writes.composer,
            Some(Target::Reply(_))
        ));
        assert!(viewer.sheet.is_none(), "a drawn sheet");
    });
}

#[gpui::test]
fn a_comment_of_macos_that_can_be_deleted_offers_it(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    viewer.update(cx, |viewer, cx| {
        for list in viewer.state.file_replies.values_mut() {
            list.rows[0].viewer_did_author = Some(true);
            list.rows[0].viewer_can_delete = Some(true);
        }
        viewer.state.touch_comments();
        cx.notify();
    });
    press(cx, "Comment actions");
    assert_eq!(LOG.take(), ["menu copy delete"]);
}

#[gpui::test]
fn a_pending_comment_of_macos_asks_with_the_alert(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    let id = uuid::Uuid::from_u128(7);
    viewer.update(cx, |viewer, cx| {
        let state = &mut viewer.state;
        state.viewer = Some("octocat".into());
        state.writes.formal.revision = state.revision.clone();
        state
            .writes
            .formal
            .annotations
            .push(pull_request_feature_core::review::Annotation {
                id,
                selection: pull_request_feature_core::review::Selection {
                    path: "Sources/Branches.swift".into(),
                    start: 2,
                    end: 2,
                    start_side: Side::Right,
                    end_side: Side::Right,
                },
                body: "**soon**".into(),
                context: Vec::new(),
            });
        state.files_version += 1;
        cx.notify();
    });
    let shown = tree(cx);
    let shown = shown.to_string();
    assert!(shown.contains("Delete pending comment"), "{shown}");
    viewer.update(cx, |viewer, cx| {
        let diff = viewer.native_diff.clone().unwrap();
        let card = format!("pending-review:{id}");
        let body = diff.read(cx).cards.drawn.bodies.get(&card).unwrap();
        let places = body.read(cx).text_places();
        assert!(
            places.iter().any(|(_, text, _)| text == "soon"),
            "{places:?}"
        );
    });
    let face = "avatar https://github.com/octocat.png?size=56".to_owned();
    assert_eq!(LOG.take(), [face]);
    press(cx, "Delete pending comment");
    assert_eq!(LOG.take(), [format!("ask pending-review:{id}")]);
    viewer.update(cx, |viewer, _| {
        assert_eq!(viewer.state.writes.formal.annotations.len(), 1);
    });
}

#[gpui::test]
fn a_card_first_measured_above_the_top_leaves_the_code_below_it(cx: &mut TestAppContext) {
    let (viewer, cx) = open(cx);
    tree(cx);
    let diff = viewer.read_with(cx, |viewer, _| viewer.native_diff.clone().unwrap());
    // Where the code below the card is in the view.
    let below = |diff: &NativeDiff| {
        let slot = &diff.files[0].slots[0];
        diff.tops[0] + HEADER + f64::from(slot.at + slot.shift + slot.height) - diff.scroll
    };
    let before = diff.update(cx, |diff, cx| {
        // As after a jump: no height yet, and only the end of the card is in view.
        diff.cards.heights.clear();
        diff.arrange(|_| {});
        let slot = &diff.files[0].slots[0];
        diff.scroll = diff.tops[0] + HEADER + f64::from(slot.at) + f64::from(EXPECTED) - 20.;
        cx.notify();
        below(diff)
    });
    tree(cx);
    let after = diff.read_with(cx, |diff, _| {
        assert_ne!(diff.files[0].slots[0].height, EXPECTED);
        below(diff)
    });
    assert!((after - before).abs() < 1., "{before} {after}");
}
