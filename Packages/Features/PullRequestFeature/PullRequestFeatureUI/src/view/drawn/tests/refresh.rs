//! What the drawn viewer says when it reads again.
use super::*;

#[gpui::test]
fn the_drawn_viewer_says_when_it_refreshes(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: drawn_host(),
            ..test_commands()
        })
    });
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    answer(&mut state, "h1", Some(&[]));
    let (viewer, cx) = cx.add_window_view(|_, cx| {
        let [focus, document, footer] = [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()];
        Viewer::new(1, state, focus, document, footer, drawn_host())
    });
    cx.simulate_accessibility_activation();
    let spoken = |cx: &mut gpui::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, _| window.debug_a11y_tree_json().unwrap_or_default())
    };
    viewer.update(cx, |viewer, cx| {
        viewer.refresh();
        cx.notify();
    });
    assert!(spoken(cx).contains("Refreshing the pull request"));
    viewer.update(cx, |viewer, cx| {
        answer(&mut viewer.state, "h1", Some(&[]));
        cx.notify();
    });
    // The outcome: "Pull request refreshed", or that some of it was not.
    assert!(spoken(cx).contains("refreshed"));
}
