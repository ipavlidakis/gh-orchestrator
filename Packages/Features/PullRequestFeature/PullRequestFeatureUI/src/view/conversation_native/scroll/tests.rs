use super::super::{ConversationView, OpenLink, model::Source};
use crate::view::scroll_bar::Scrolls;
use gpui::{Modifiers, MouseButton, TestAppContext, point, px};
use std::rc::Rc;

#[gpui::test]
fn the_scroll_bar_pages_on_its_track_and_drags_its_thumb(cx: &mut TestAppContext) {
    let sources: Vec<Source> = (0..60)
        .map(|number| Source {
            id: number.to_string(),
            author: "fixture".into(),
            html: "<p>one</p><p>two</p>".into(),
            ..Default::default()
        })
        .collect();
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let open: OpenLink = Rc::new(|_, _| {});
        ConversationView::new(&sources, open, |_, _, _, _, _| {}, cx)
    });
    cx.run_until_parked();
    let bounds = view.read_with(cx, |view, _| view.list.viewport_bounds());
    let scroll = |cx: &mut gpui::VisualTestContext| view.read_with(cx, |view, _| view.content().1);
    let at = |y| point(bounds.right() - px(5.), y);

    // The track below the thumb moves a page.
    cx.simulate_click(at(bounds.bottom() - px(10.)), Modifiers::default());
    let paged = scroll(cx);
    assert!(paged > 0., "{paged}");
    cx.update(|_, cx| view.update(cx, |view, cx| view.scroll_bar_to(0., cx)));
    cx.run_until_parked();

    // The thumb follows the pointer to the end.
    let top = at(bounds.top() + px(6.));
    cx.simulate_mouse_down(top, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(bounds.bottom()), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(bounds.bottom()), MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let (all, end) = view.read_with(cx, |view, _| view.content());
    assert!(end > paged * 2., "{end} of {all}");
    // A drag of the bar selects no text.
    view.read_with(cx, |view, _| assert!(view.selected_text().is_none()));
}
