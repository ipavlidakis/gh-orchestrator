//! What a screen reader hears about the comments.

use super::{
    super::model::{Row, RowKind},
    *,
};
use serde_json::Value;

fn source(id: &str, row: Option<RowKind>) -> Source {
    Source {
        id: id.into(),
        author: id.into(),
        note: "1 d ago".into(),
        markdown: format!("body of {id}"),
        row: row.map(|kind| Row {
            kind,
            open: true,
            thread: "t".into(),
            path: "a.rs:1".into(),
            state: "Open".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The names and texts below a node, in reading order.
fn heard(tree: &Value, id: &str, out: &mut Vec<String>) {
    let node = &tree["nodes"][id];
    let aria = &node["aria"];
    out.extend(
        aria["label"]
            .as_str()
            .or(aria["value"].as_str())
            .map(str::to_owned),
    );
    for child in node["children"].as_array().into_iter().flatten() {
        heard(tree, child.as_str().unwrap(), out);
    }
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let json = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    serde_json::from_str(&json).unwrap()
}

/// What each node with this name holds.
fn inside(tree: &Value, name: &str) -> Vec<String> {
    let nodes = tree["nodes"].as_object().unwrap();
    let mut out = Vec::new();
    for (id, node) in nodes {
        if node["aria"]["label"] == name {
            heard(tree, id, &mut out);
        }
    }
    assert!(!out.is_empty(), "no {name}: {tree}");
    out
}

#[gpui::test]
fn every_header_names_its_kind_author_and_time_before_its_body(cx: &mut TestAppContext) {
    let mut review = source("rev", Some(RowKind::Card));
    let row = review.row.as_mut().unwrap();
    row.verb = "approved these changes".into();
    row.verdict = Some(crate::view::conversation_native::Verdict::Approved);
    let sources = [
        source("des", None),
        source("com", Some(RowKind::Card)),
        review,
        source("thr", Some(RowKind::Thread)),
        source("rep", Some(RowKind::Reply)),
        source("sha", Some(RowKind::Commit)),
        source("eve", Some(RowKind::Event)),
    ];
    let (_, cx) =
        cx.add_window_view(|_, cx| ConversationView::new(&sources, Rc::new(|_, _| {}), menu, cx));
    cx.simulate_resize(gpui::size(gpui::px(900.), gpui::px(2000.)));
    let tree = tree(cx);
    let nodes = tree["nodes"].as_object().unwrap();
    let root = nodes
        .keys()
        .find(|id| {
            let child = Value::from(id.as_str());
            !nodes.values().any(|node| {
                node["children"]
                    .as_array()
                    .is_some_and(|c| c.contains(&child))
            })
        })
        .unwrap();
    let mut all = Vec::new();
    heard(&tree, root, &mut all);
    let at = |part: &str| {
        let found = all.iter().position(|said| said.contains(part));
        found.unwrap_or_else(|| panic!("no {part}: {all:?}"))
    };
    let order = [
        "Description by des, 1 d ago",
        "body of des",
        "Comment by com, 1 d ago",
        "body of com",
        "Review by rev, 1 d ago, approved",
        "body of rev",
        "Review thread by thr, 1 d ago, a.rs:1, Open",
        "Comment by thr, 1 d ago",
        "body of thr",
        "Reply by rep, 1 d ago",
        "body of rep",
        "Commit by sha, 1 d ago",
        "Event by eve, 1 d ago",
    ];
    let places = order.map(at);
    assert!(places.is_sorted(), "{places:?}: {all:?}");
}

#[gpui::test]
fn inside_another_view_one_article_holds_a_comment(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(crate::commands::Commands {
            native_host: crate::host::drawn_host(),
            ..crate::view::native_diff::tests::test_commands()
        })
    });
    let mut first = source("one", None);
    first.html = "<h2>Head</h2><p>first block</p>".into();
    let sources = [first, source("two", None)];
    let (view, cx) = cx.add_window_view(|_, cx| {
        let menu = crate::commands::commands(cx).show_menu;
        ConversationView::new(&sources, Rc::new(|_, _| {}), menu, cx).flowing()
    });
    let reactions = crate::view::conversation_native::Reactions {
        can_react: true,
        ..Default::default()
    };
    let answers = crate::view::conversation_native::Answers {
        idle: true,
        comments: [("one".to_owned(), reactions)].into(),
        ..Default::default()
    };
    view.update(cx, |view, cx| view.set_answers(Rc::new(answers), cx));
    let tree = tree(cx);
    let comment = inside(&tree, "Comment by one, 1 d ago");
    for part in ["Head", "first block", "Comment reactions", "Add reaction"] {
        assert!(
            comment.iter().any(|said| said == part),
            "{part}: {comment:?}"
        );
    }
    assert!(
        !comment.iter().any(|said| said == "body of two"),
        "{comment:?}"
    );
    assert!(inside(&tree, "Comment by two, 1 d ago").contains(&"body of two".to_owned()));
}
