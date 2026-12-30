//! The cards and threads of the timeline.

use super::{
    super::model::{Row, RowKind},
    *,
};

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
