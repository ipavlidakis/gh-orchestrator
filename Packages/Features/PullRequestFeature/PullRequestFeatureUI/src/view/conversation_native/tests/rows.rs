//! The cards and threads of the timeline.

use super::{
    super::model::{Row, RowKind},
    *,
};
use crate::{
    commands::Commands,
    host::drawn_host,
    view::{
        Viewer,
        native_diff::tests::{answer, test_commands},
    },
};
use gh_presentation::Link;
use pull_request_feature_core::state::State;

fn source(id: &str, kind: RowKind, parent: Option<&str>, open: bool) -> Source {
    Source {
        id: id.into(),
        author: "a".into(),
        markdown: "text".into(),
        row: Some(Row {
            kind,
            parent: parent.map(Into::into),
            open,
            thread: "t".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[gpui::test]
fn a_closed_row_hides_all_that_is_below_it(cx: &mut TestAppContext) {
    let sources = [
        source("review", RowKind::Card, None, true),
        source("thread", RowKind::Thread, Some("review"), false),
        source("reply", RowKind::Reply, Some("thread"), true),
    ];
    let view = cx.new(|cx| ConversationView::new(&sources, Rc::new(|_, _| {}), menu, cx));
    view.update(cx, |view, cx| {
        let shows = |view: &ConversationView| [0, 1, 2].map(|card| !view.rows(card).is_empty());
        // The thread starts closed, so its reply is out of the list.
        assert_eq!(shows(view), [true, true, false]);
        view.toggle(1, CARD, cx);
        assert_eq!(shows(view), [true, true, true]);
        view.toggle(0, CARD, cx);
        assert_eq!(shows(view), [true, false, false]);
        assert_eq!(view.list.item_count(), view.rows(0).len());
    });
}

#[gpui::test]
fn the_blocks_of_a_card_have_space_between_them(cx: &mut TestAppContext) {
    let mut card = source("review", RowKind::Card, None, true);
    card.html = "<p>a</p><p>b</p>".into();
    let (view, cx) = cx
        .add_window_view(move |_, cx| ConversationView::new(&[card], Rc::new(|_, _| {}), menu, cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        let registry = view.registry.borrow();
        let [a, b] = [0, 1].map(|block| {
            let text = view.bodies[0].starts[block];
            registry[&(0, text)].layout.bounds()
        });
        assert_eq!(b.top() - a.bottom(), gpui::px(16.));
    });
}

#[gpui::test]
fn a_named_comment_opens_its_thread_once(cx: &mut TestAppContext) {
    let sources = [
        source("review", RowKind::Card, None, true),
        source("thread", RowKind::Thread, Some("review"), false),
        source("reply", RowKind::Reply, Some("thread"), true),
    ];
    let view = cx.new(|cx| ConversationView::new(&sources, Rc::new(|_, _| {}), menu, cx));
    view.update(cx, |view, cx| {
        view.toggle(0, CARD, cx);
        view.reveal_comment(1, "reply", cx);
        assert!(!view.rows(2).is_empty());
        // The same request does not undo what the person did afterwards.
        view.toggle(0, CARD, cx);
        view.reveal_comment(1, "reply", cx);
        assert!(view.rows(2).is_empty());
    });
}

#[gpui::test]
fn the_permalink_of_a_row_opens_outside(cx: &mut TestAppContext) {
    let mut row = source("thread", RowKind::Thread, None, true);
    row.row.as_mut().unwrap().url = Some("https://e.test/permalink".into());
    let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = opened.clone();
    let view = cx.new(|cx| {
        let open: OpenLink = Rc::new(move |url, _| seen.borrow_mut().push(url.to_owned()));
        ConversationView::new(&[row], open, menu, cx)
    });
    view.update(cx, |view, cx| {
        view.follow(0, "https://e.test/permalink", cx);
        view.follow(0, "https://e.test/in-a-body", cx);
    });
    cx.run_until_parked();
    assert_eq!(
        *opened.borrow(),
        [
            "browser:https://e.test/permalink",
            "https://e.test/in-a-body"
        ]
    );
}

#[gpui::test]
fn a_task_box_asks_for_its_other_state(cx: &mut TestAppContext) {
    let mut card = source("comment", RowKind::Card, None, true);
    card.html = "<ul><li><input type=\"checkbox\"> one</li>\
                 <li><input type=\"checkbox\" checked> two</li></ul>"
        .into();
    card.markdown = "- [ ] one\n- [x] two".into();
    for (editable, expected) in [(false, vec![]), (true, vec!["task:1:false:01:comment"])] {
        card.tasks = editable;
        let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = opened.clone();
        let sources = [card.clone()];
        let view = cx.new(|cx| {
            let open: OpenLink = Rc::new(move |url, _| seen.borrow_mut().push(url.to_owned()));
            ConversationView::new(&sources, open, menu, cx)
        });
        view.update(cx, |view, cx| {
            let second = view.bodies[0].tasks.iter().find(|(_, task)| task.0 == 1);
            let text = *second.expect("a second task").0;
            view.press_task(0, text, cx);
        });
        cx.run_until_parked();
        assert_eq!(*opened.borrow(), expected);
    }
}

#[gpui::test]
fn boxes_that_are_not_the_tasks_of_the_markdown_stay_read_only(cx: &mut TestAppContext) {
    let list =
        "<ul><li><input type=\"checkbox\"> one</li><li><input type=\"checkbox\"> two</li></ul>";
    let stray = format!("<p>x <input type=\"checkbox\"></p>{list}");
    for (markdown, html, editable) in [
        ("- [ ] one\n- [ ] two", list, true),
        // The second line is code for the scan, and a box in the HTML.
        ("- [ ] one\n```\n- [ ] two\n```", list, false),
        ("- [ ] one\n- [ ] two", stray.as_str(), false),
        ("- [ ] one\n- [x] two", list, false),
    ] {
        let mut card = source("comment", RowKind::Card, None, true);
        (card.markdown, card.html, card.tasks) = (markdown.into(), html.into(), true);
        let view = cx.new(|cx| {
            let open: OpenLink = Rc::new(|_, _| {});
            ConversationView::new(&[card], open, menu, cx)
        });
        view.update(cx, |view, _| {
            assert_eq!(view.bodies[0].editable, editable, "{markdown}")
        });
    }
}

#[gpui::test]
fn view_all_activity_returns_to_the_reading_place(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<p>x</p>", cx);
    let all: Vec<_> = (0..60)
        .map(|at| source(&at.to_string(), RowKind::Card, None, true))
        .collect();
    let place = gpui::ListOffset {
        item_ix: 30,
        offset_in_item: gpui::px(5.),
    };
    view.update(cx, |view, cx| view.show(&all, false, cx));
    cx.run_until_parked();
    view.update(cx, |view, _| view.list.scroll_to(place));
    cx.run_until_parked();
    let top = |view: &ConversationView| {
        let top = view.list.logical_scroll_top();
        let card = view.keys.iter().enumerate();
        let card = card.filter(|(card, _)| view.rows(*card).contains(&top.item_ix));
        let name = card.map(|(_, key)| key.name().to_owned()).next();
        (name, top.offset_in_item)
    };
    let read = view.read_with(cx, |view, _| top(view));
    // A second filter does not replace the place that the first one kept.
    for some in [&all[..3], &all[40..]] {
        view.update(cx, |view, cx| view.show(some, true, cx));
        cx.run_until_parked();
    }
    view.update(cx, |view, cx| view.show(&all, false, cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| assert_eq!(top(view), read));
}

#[gpui::test]
fn the_task_box_of_a_review_sends_the_task(cx: &mut TestAppContext) {
    let sent = Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = sent.clone();
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            set_task: Rc::new(move |_, task, _| seen.borrow_mut().push(task.to_owned())),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let review = &mut state.activity.rows[0];
    review.kind = "PullRequestReview".into();
    review.body = "- [ ] Start the next round now".into();
    review.body_html =
        Some("<ul><li><input type=\"checkbox\"> Start the next round now</li></ul>".into());
    review.viewer_can_update = Some(true);
    let id = review.id.clone();
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.run_until_parked();
    let view = viewer.read_with(cx, |viewer, _| {
        viewer.conversation_view.as_ref().unwrap().1.clone()
    });
    view.update(cx, |view, cx| {
        let card = view.keys.iter().position(|key| key.name() == id).unwrap();
        let text = *view.bodies[card].tasks.keys().next().expect("a task box");
        view.press_task(card, text, cx);
    });
    cx.run_until_parked();
    assert_eq!(*sent.borrow(), [format!("0:true:0:{id}")]);
}
