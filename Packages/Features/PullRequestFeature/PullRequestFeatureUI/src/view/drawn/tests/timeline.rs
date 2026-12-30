//! The rows of the timeline.

use super::super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::{
        conversation_native::RowKind,
        native_diff::tests::{answer, test_commands},
    },
};
use gh_presentation::Link;
use gpui::TestAppContext;

#[gpui::test]
fn the_timeline_draws_its_events_and_follows_the_filter(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let events = [
        serde_json::json!({"id":"0123456789abcdef","__typename":"PullRequestCommit",
            "body":"Cache the lookups","createdAt":1.0,"url":"https://github.com/octo-labs/workbench/commit/0123456"}),
        serde_json::json!({"id":"pushed","__typename":"HeadRefForcePushedEvent","body":"","createdAt":2.0,
            "before":"aaaaaaaaaa","after":"bbbbbbbbbb",
            "author":{"login":"pusher","url":"https://github.com/pusher"}}),
    ];
    for event in events {
        let row = serde_json::from_value(event).unwrap();
        state.activity.rows.push(row);
    }
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    viewer.update(cx, |viewer, _| {
        let sources = viewer.sources();
        let find = |id| sources.iter().find(|source| source.id == id).unwrap();
        let [pushed, commit] = [find("pushed"), find("0123456789abcdef")];
        assert_eq!(pushed.author, "pusher");
        let row = pushed.row.as_ref().unwrap();
        assert_eq!(row.kind, RowKind::Event);
        assert_eq!(
            row.verb,
            "force-pushed the head branch from aaaaaaa to bbbbbbb"
        );
        assert_eq!(row.author_url.as_deref(), Some("https://github.com/pusher"));
        assert_eq!(commit.markdown, "Cache the lookups");
        let row = commit.row.as_ref().unwrap();
        assert_eq!(row.kind, RowKind::Commit);
        assert!(row.url.as_ref().unwrap().ends_with("/commit/0123456"));

        viewer
            .state
            .set_activity_filter(Some(crate::activity::ActivityFilter::Commits));
        let ids: Vec<_> = viewer
            .sources()
            .into_iter()
            .map(|source| source.id)
            .collect();
        assert_eq!(ids, ["head", "summary", "0123456789abcdef"]);
    });
}
