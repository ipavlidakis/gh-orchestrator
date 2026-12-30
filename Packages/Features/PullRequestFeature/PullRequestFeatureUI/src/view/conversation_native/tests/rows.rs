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
