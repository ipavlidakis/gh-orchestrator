//! Regressions from the review of the proof.

use super::{super::render::key, *};

fn focused(view: &gpui::Entity<ConversationView>, cx: &mut VisualTestContext) {
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn tab_scrolls_to_a_link_far_down_in_one_block(cx: &mut TestAppContext) {
    let items = "<li><a href=\"https://e.test\">item</a></li>".repeat(300);
    let (view, _, cx) = open(&format!("<ul>{items}</ul>"), cx);
    focused(&view, cx);
    for _ in 0..200 {
        cx.dispatch_action(Tab);
        draw(cx);
    }
    view.read_with(cx, |view, _| {
        let (card, text, link) = view.keyboard.unwrap();
        assert_eq!(text, 199);
        let byte = view.bodies[card].texts[text].links[link].0.start;
        assert!(view.in_view(card, text, byte));
    });
}

#[gpui::test]
fn a_summary_is_one_tab_stop_in_reading_order(cx: &mut TestAppContext) {
    let (view, opened, cx) = open(
        "<details><summary>more</summary><p>x</p></details>\
         <p><a href=\"https://e.test/1\">one</a> <a href=\"https://e.test/2\">two</a></p>",
        cx,
    );
    focused(&view, cx);
    cx.dispatch_action(Tab);
    cx.dispatch_action(Press);
    view.read_with(cx, |view, _| assert_eq!(view.toggled.len(), 1));
    cx.dispatch_action(Tab);
    cx.dispatch_action(Press);
    cx.dispatch_action(Tab);
    cx.dispatch_action(Tab);
    view.read_with(cx, |view, _| assert_eq!(view.keyboard, None));
    assert_eq!(*opened.borrow(), ["https://e.test/1"]);
}

#[test]
fn a_large_text_index_stays_in_the_ids_of_its_card() {
    assert_ne!(key(0, 4096 << 8), key(1, 0));
}

#[test]
fn a_trimmed_task_has_no_empty_link() {
    let parsed = body("<ul><li><input type=\"checkbox\"><a href=\"#a\"> </a>task</li></ul>");
    assert_eq!(parsed.texts[0].text, "task");
    assert!(parsed.texts[0].links.is_empty());
}

#[gpui::test]
fn a_percent_encoded_fragment_finds_its_anchor(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<a id=\"user-content-é\"></a><p>target</p>", cx);
    view.update(cx, |view, cx| {
        view.follow(0, "#%C3%A9", cx);
        assert_eq!(view.reveal, Some((0, 0, 0)));
    });
}

#[gpui::test]
fn a_drag_scroll_that_ends_can_start_again(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<p>short</p>", cx);
    let from = at(&view, cx, 0, 0);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let below = point(from.x, gpui::px(5000.));
    cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |view, _| assert!(view.pointer.scrolling()));
    for _ in 0..4 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
    }
    view.read_with(cx, |view, _| assert!(!view.pointer.scrolling()));
}

#[gpui::test]
fn comments_with_the_same_id_keep_their_own_state(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<p>x</p>", cx);
    let html = "<details><summary>s</summary><p>x</p></details>";
    let sources = [source("same", html), source("same", "<p>other</p>")];
    view.update(cx, |view, cx| {
        view.set_sources(&sources, cx);
        view.toggle(0, 0, cx);
        view.set_sources(&sources, cx);
        assert!(view.toggled.contains(&(0, 0)));
    });
}

#[gpui::test]
fn a_view_that_opens_empty_starts_at_the_top(cx: &mut TestAppContext) {
    let tall = "<p>line</p>".repeat(80);
    let (view, cx) = cx.add_window_view(|_, cx| {
        let open: OpenLink = Rc::new(|_, _| {});
        ConversationView::new(&[], open, menu, cx)
    });
    cx.run_until_parked();
    let sources = [source("0", &tall), source("1", &tall)];
    view.update(cx, |view, cx| view.set_sources(&sources, cx));
    cx.run_until_parked();
    view.read_with(cx, |view, _| {
        assert_eq!(view.list.logical_scroll_top().item_ix, 0)
    });
}
