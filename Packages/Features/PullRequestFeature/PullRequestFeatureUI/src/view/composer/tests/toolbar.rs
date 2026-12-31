//! The sidebar toggle in the sections that have no sidebar.
use super::*;
use gh_presentation::Section;

fn sidebar(test: &mut Test<'_>) -> (bool, serde_json::Value) {
    let tree: serde_json::Value = serde_json::from_str(&test.tree()).unwrap();
    let node = tree["nodes"].as_object().unwrap().values().find(|node| {
        let label = node["aria"]["label"].as_str().unwrap_or_default();
        label == "Sidebar" || label.ends_with(" sidebar")
    });
    let shown = test.view.read_with(test.cx, |view, _| view.show_sidebar);
    (shown, node.expect("the toggle stays").clone())
}

fn press(test: &mut Test<'_>) {
    test.cx.simulate_click(
        gpui::point(gpui::px(24.), gpui::px(26.)),
        Default::default(),
    );
    test.cx.run_until_parked();
}

#[gpui::test]
fn the_sidebar_toggle_stays_and_does_nothing_without_a_sidebar(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.change(|state| state.select_section(Section::Conversation));
    press(&mut test);
    assert!(!sidebar(&mut test).0, "the toggle is at the pointer");
    for section in [Section::Comments, Section::Merge] {
        test.change(|state| state.select_section(section));
        press(&mut test);
        let (shown, node) = sidebar(&mut test);
        assert!(!shown, "a press does nothing");
        assert_eq!(node["aria"]["label"], "Sidebar");
        for _ in 0..30 {
            test.keys("tab");
            let tree: serde_json::Value = serde_json::from_str(&test.tree()).unwrap();
            let focused = tree["gpui_focus"].as_str().unwrap_or_default();
            assert_ne!(tree["nodes"][focused]["aria"]["label"], "Sidebar");
        }
    }
    test.change(|state| state.select_section(Section::Conversation));
    press(&mut test);
    assert!(sidebar(&mut test).0, "it works again");
}
