use super::*;
use pull_request_feature_core::native_diff::{FileDiff, Layout};

fn file(body: Body) -> File {
    let mut cards = Cards::default();
    let anchor = |id: &str, line, line_only| Anchor {
        id: SharedString::from(id.to_owned()),
        side: Side::Right,
        line,
        line_only,
    };
    let anchors = vec![
        anchor("last", 3, false),
        anchor("first", 1, false),
        anchor("outdated", 0, false),
        anchor("second on 1", 1, false),
        anchor("pending, not in the diff", 9, true),
    ];
    cards.anchors.insert("a".into(), anchors);
    cards.heights.insert("first".into(), 50.);
    let slots = cards.slots("a", &body);
    File {
        path: "a".into(),
        additions: 0,
        deletions: 0,
        viewed: false,
        pending: false,
        retry: false,
        error: None,
        collapsed: false,
        open: true,
        empty: "".into(),
        body,
        slots,
    }
}

#[test]
fn cards_take_space_between_the_lines_and_keep_the_place_in_the_view() {
    let diff = FileDiff::parse("@@ -1,3 +1,3 @@\n a\n b\n c").unwrap();
    let layout = Layout::new(&diff, false);
    let file = file(Body::Diff(Arc::new(diff), Arc::new(layout)));
    let ids: Vec<_> = file.slots.iter().map(|slot| slot.id.as_ref()).collect();
    assert_eq!(ids, ["outdated", "first", "second on 1", "last"]);
    assert!(file.slots[0].file_level && !file.slots[1].file_level);
    let parts: Vec<_> = file.parts().collect();
    assert_eq!(
        parts,
        [
            (180., 0. ..20.),
            (180. + 50. + 180., 20. ..60.),
            (3. * 180. + 50., 60. ..68.)
        ]
    );
    for y in [0., 100., 185., 210., 300., 500., file.height() - 1.] {
        assert_eq!(file.position(&file.place(y)), y);
    }
}

#[test]
fn a_file_without_lines_shows_only_the_cards_of_the_file() {
    let file = file(Body::Message("Binary".into()));
    assert_eq!(file.slots.len(), 4);
    assert!(
        file.slots
            .iter()
            .all(|slot| slot.file_level && slot.at == 0.)
    );
}
