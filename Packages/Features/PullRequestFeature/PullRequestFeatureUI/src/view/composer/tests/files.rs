//! Files changed as the whole viewer shows it: the start file in the list, and the place.
use super::*;
use gh_presentation::Section;
use serde_json::json;

/// Sixty added files in one folder. The first thirty are viewed.
fn many(state: &mut State) {
    let row = state.files.rows[0].clone();
    let head = state.revision.clone().unwrap().head_ref_oid;
    state.files.rows = (0..60)
        .map(|index| {
            let mut row = row.clone();
            row.path = format!("src/f{index:02}.rs");
            row.viewer_viewed_state = if index < 30 { "VIEWED" } else { "UNVIEWED" }.into();
            row
        })
        .collect();
    let patch = format!("@@ -0,0 +1,20 @@{}", "\n+line".repeat(20));
    let patches: Vec<_> = (state.files.rows.iter())
        .map(|row| json!({"filename":row.path,"sha":head,"patch":patch}))
        .collect();
    state.patches = serde_json::from_value(json!(patches)).unwrap();
    state.files_version += 1;
    state.file_data_epoch += 1;
}

fn diff_scroll(test: &mut Test<'_>) -> f64 {
    test.view.read_with(test.cx, |view, cx| {
        view.native_diff.as_ref().unwrap().read(cx).scroll()
    })
}

#[gpui::test]
fn files_changed_opens_at_the_first_open_file_and_keeps_the_reading_place(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.change(|state| {
        state.select_section(Section::Files);
        many(state);
    });
    test.cx.update(|window, _| window.refresh());
    test.cx.run_until_parked();
    test.view.read_with(test.cx, |view, _| {
        assert_eq!(view.sidebar.visible_file.as_deref(), Some("src/f30.rs"));
        let selected = view.state.selected.as_ref().unwrap();
        assert_eq!(selected.path, "src/f30.rs");
        // The folder is the first row of the list.
        let row = view.sidebar_scroll.bounds_for_item(31).unwrap();
        let list = view.sidebar_scroll.bounds();
        let top = row.top() + view.sidebar_scroll.offset().y;
        assert!(view.sidebar_scroll.offset().y < px(0.), "the list scrolled");
        assert!(top >= list.top() && top < list.bottom(), "{row:?} {list:?}");
    });

    let start = diff_scroll(&mut test);
    assert!(start > 1_000., "{start}");
    test.cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(px(700.), px(400.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-200.))),
        ..Default::default()
    });
    test.cx.run_until_parked();
    let place = diff_scroll(&mut test);
    assert_eq!(place, start + 200.);
    test.change(|state| state.select_section(Section::Conversation));
    test.change(|state| state.select_section(Section::Files));
    assert_eq!(diff_scroll(&mut test), place);
}
