//! The viewer on a system without a document renderer.
use super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::native_diff::tests::{answer, test_commands},
};
use gh_presentation::{Link, Section};
use gpui::{TestAppContext, px, size};

#[gpui::test]
fn every_section_draws_without_the_native_services(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let focus = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        let [focus, document, footer] = focus;
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(820.)));
    for section in [
        Section::Conversation,
        Section::Comments,
        Section::Checks,
        Section::Files,
    ] {
        viewer.update(cx, |viewer, cx| {
            viewer.state.select_section(section);
            answer(&mut viewer.state, "h1", None);
            cx.notify();
        });
        cx.run_until_parked();
    }
    viewer.read_with(cx, |viewer, _| {
        let ids: Vec<_> = viewer
            .sources()
            .into_iter()
            .map(|source| source.id)
            .collect();
        // The description, then the newest first.
        assert_eq!(ids, ["summary", "issue-99", "review-7", "issue-1"]);
        assert!(viewer.conversation_view.is_some());
        assert!(viewer.conversation_sent.is_none(), "no document was sent");
    });
}
