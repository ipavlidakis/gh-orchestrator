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

mod folds {
    use super::*;
    use crate::view::Viewer;
    use crate::view::native_diff::tests::{answer, test_commands};
    use crate::{commands::Commands, host::drawn_host};
    use gpui::{Entity, TestAppContext, VisualTestContext};

    const CARD: &str = "file-thread:thread-3";

    fn frames(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, cx| window.simulate_next_frame(cx));
        }
    }

    /// Files changed with one thread on the new line 2.
    fn open(resolved: bool, cx: &mut TestAppContext) -> (Entity<Viewer>, &mut VisualTestContext) {
        cx.update(|cx| {
            cx.set_global(Commands {
                native_host: drawn_host(),
                ..test_commands()
            })
        });
        let link = "https://github.com/octo-labs/workbench/pull/42/files";
        let mut state = State::new(gh_presentation::Link::parse(link).unwrap());
        let patch = (
            "Sources/Branches.swift",
            "@@ -1,3 +1,3 @@\n a\n b\n c".into(),
        );
        answer(&mut state, "h1", Some(&[patch]));
        state.file_threads.rows[0].is_resolved = resolved;
        let (viewer, cx) = cx.add_window_view(|_, cx| {
            let [focus, document, footer] =
                [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
            Viewer::new(1, state, focus, document, footer, drawn_host())
        });
        cx.simulate_resize(size(px(1180.), px(1000.)));
        frames(cx);
        (viewer, cx)
    }

    fn change(
        viewer: &Entity<Viewer>,
        cx: &mut VisualTestContext,
        change: impl FnOnce(&mut State),
    ) {
        viewer.update(cx, |viewer, cx| {
            change(&mut viewer.state);
            viewer.state.touch_comments();
            cx.notify();
        });
        frames(cx);
    }

    fn resolve(viewer: &Entity<Viewer>, cx: &mut VisualTestContext, resolved: bool) {
        change(viewer, cx, |state| {
            state.file_threads.rows[0].is_resolved = resolved;
        });
    }

    fn press(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) {
        let diff = viewer.read_with(cx, |viewer, _| viewer.native_diff.clone().unwrap());
        diff.update(cx, |diff, cx| diff.toggle_card(CARD, cx));
        frames(cx);
    }

    /// Whether the card is open, and the height of the document.
    fn card(viewer: &Entity<Viewer>, cx: &mut VisualTestContext) -> (bool, f64) {
        let diff = viewer.read_with(cx, |viewer, _| viewer.native_diff.clone().unwrap());
        diff.read_with(cx, |diff, _| {
            let card = &diff.cards.contents[CARD];
            (card["expanded"] == true, diff.height())
        })
    }

    #[gpui::test]
    fn a_resolved_thread_starts_folded_and_a_press_stays_over_a_refresh(cx: &mut TestAppContext) {
        let (viewer, cx) = open(true, cx);
        let (expanded, folded) = card(&viewer, cx);
        assert!(!expanded);
        press(&viewer, cx);
        let (expanded, open) = card(&viewer, cx);
        assert!(expanded && open > folded + 50., "{open} {folded}");
        change(&viewer, cx, |_| {});
        assert_eq!(card(&viewer, cx), (true, open));
        press(&viewer, cx);
        assert_eq!(card(&viewer, cx), (false, folded));
    }

    #[gpui::test]
    fn resolving_folds_a_card_and_reopening_opens_it(cx: &mut TestAppContext) {
        let (viewer, cx) = open(false, cx);
        assert!(card(&viewer, cx).0);
        // Folded by the person before the change.
        press(&viewer, cx);
        resolve(&viewer, cx, true);
        assert!(!card(&viewer, cx).0);
        resolve(&viewer, cx, false);
        assert!(card(&viewer, cx).0);
        // Opened by the person while resolved.
        resolve(&viewer, cx, true);
        press(&viewer, cx);
        assert!(card(&viewer, cx).0);
        resolve(&viewer, cx, false);
        assert!(card(&viewer, cx).0);
        resolve(&viewer, cx, true);
        assert!(!card(&viewer, cx).0);
    }

    #[gpui::test]
    fn a_link_to_the_line_of_a_folded_card_opens_it(cx: &mut TestAppContext) {
        let (viewer, cx) = open(true, cx);
        let digest = "a".repeat(64);
        let link = format!("https://github.com/octo-labs/workbench/pull/42/files#diff-{digest}R2");
        viewer.update(cx, |viewer, cx| {
            // A link replaces the thread that was opened before it.
            viewer.state.card_focus = Some("another".into());
            viewer
                .state
                .present(gh_presentation::Link::parse(&link).unwrap());
            viewer.state.resolve(|_| Some(digest.clone()));
            cx.notify();
        });
        frames(cx);
        assert!(card(&viewer, cx).0);
    }

    #[gpui::test]
    fn opening_a_thread_opens_its_card_without_a_line(cx: &mut TestAppContext) {
        let (viewer, cx) = open(true, cx);
        change(&viewer, cx, |state| {
            state.card_focus = Some("thread-3".into());
            state.navigation += 1;
        });
        assert!(card(&viewer, cx).0);
        // The same jump again, after the person folded the card.
        press(&viewer, cx);
        change(&viewer, cx, |state| state.navigation += 1);
        assert!(card(&viewer, cx).0);
    }
}
