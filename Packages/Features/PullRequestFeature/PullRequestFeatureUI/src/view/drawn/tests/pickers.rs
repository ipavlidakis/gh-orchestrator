//! The sidebar gears of the drawn viewer.

use super::super::super::*;
use crate::{
    commands::Commands,
    host::drawn_host,
    view::native_diff::tests::{answer, test_commands},
};
use gh_presentation::Link;
use gpui::{TestAppContext, px, size};

#[gpui::test]
fn without_the_project_scope_only_the_projects_gear_is_missing(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", None);
    let summary = state.summary.as_mut().unwrap();
    summary.repository =
        serde_json::from_value(serde_json::json!({"viewerPermission":"TRIAGE"})).ok();
    summary.viewer_can_assign = Some(true);
    summary.assignees =
        serde_json::from_value(serde_json::json!({"nodes":[],"pageInfo":{"hasNextPage":false}}))
            .ok();
    summary.labels =
        serde_json::from_value(serde_json::json!({"nodes":[],"pageInfo":{"hasNextPage":false}}))
            .ok();
    summary.viewer_can_label = Some(true);
    state.project_items = None;
    state.errors.insert(
        Resource::ProjectItems,
        "GitHub CLI cannot use projects.".into(),
    );
    let (_, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [(); 3].map(|()| cx.focus_handle());
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_resize(size(px(1180.), px(2000.)));
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("GitHub CLI cannot use projects."), "{tree}");
    for gear in ["reviewers", "assignees", "labels", "milestone"] {
        assert!(tree.contains(&format!("Edit {gear}")), "{gear}: {tree}");
    }
    assert!(!tree.contains("Edit projects"), "{tree}");
}
