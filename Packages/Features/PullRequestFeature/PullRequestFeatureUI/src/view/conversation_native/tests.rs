mod review;

use super::{
    model::{Body, Node, Source},
    select::{Pos, Selection, nearer, snap},
    *,
};
use gpui::{Modifiers, MouseDownEvent, Point, TestAppContext, VisualTestContext, point};
use std::{cell::RefCell, rc::Rc};

fn body(html: &str) -> Body {
    Body::new(&Source {
        id: "a".into(),
        author: "a".into(),
        html: html.into(),
        markdown: "raw".into(),
        event: None,
    })
}

fn everything(bodies: &[Body]) -> String {
    let card = bodies.len() - 1;
    let selection = Selection {
        anchor: Pos::default()..Pos::default(),
        head: Pos {
            card,
            text: bodies[card].texts.len() - 1,
            byte: usize::MAX,
        },
    };
    selection.copied(bodies, |_, _| true).unwrap()
}

#[test]
fn a_copy_has_the_line_breaks_of_the_reading_order() {
    let bodies = [
        body(
            "<h2>T</h2><p>one<br>two</p><ul><li>a</li><li>b<ul><li>c</li></ul></li></ul>\
             <pre>x\n  y\n</pre><table><tr><th>h</th><th></th></tr><tr><td>1</td><td>2</td></tr></table>\
             <p>end</p>",
        ),
        body("<p>next card</p>"),
    ];
    assert_eq!(
        everything(&bodies),
        "T\n\none\ntwo\n\na\nb\nc\n\nx\n  y\n\nh\t\n1\t2\n\nend\n\nnext card"
    );
}

#[test]
fn a_selection_starts_and_ends_inside_texts_in_either_direction() {
    let bodies = [body("<p>alpha</p><ul><li>beta</li></ul><pre>gamma</pre>")];
    let at = |text, byte| Pos {
        card: 0,
        text,
        byte,
    };
    let forward = Selection {
        anchor: at(0, 3)..at(0, 3),
        head: at(2, 2),
    };
    let backward = Selection {
        anchor: at(2, 2)..at(2, 2),
        head: at(0, 3),
    };
    for selection in [forward, backward] {
        assert_eq!(
            selection.copied(&bodies, |_, _| true).unwrap(),
            "ha\n\nbeta\n\nga"
        );
        assert_eq!(selection.in_text(0, 1, "beta"), Some(0..4));
    }
}

#[test]
fn closed_details_are_not_copied() {
    let bodies = [body(
        "<p>a</p><details><summary>s</summary><p>hidden</p></details><p>b</p>",
    )];
    let selection = Selection {
        anchor: Pos::default()..Pos::default(),
        head: Pos {
            card: 0,
            text: 3,
            byte: 1,
        },
    };
    assert_eq!(
        selection
            .copied(&bodies, |_, within| within.is_empty())
            .unwrap(),
        "a\n\ns\n\nb"
    );
}

#[test]
fn links_keep_their_bytes_and_tasks_become_markers() {
    let code = body("<pre><a href=\"#a\">x\n</a></pre>");
    assert_eq!(code.texts[0].links[0].0, 0..1);
    let parsed = body(
        "<p>é <a href=\"https://e.test\"><strong>ö</strong>k</a></p>\
         <ul><li><input type=\"checkbox\" checked> done</li></ul>",
    );
    let text = &parsed.texts[0];
    assert_eq!(&text.text[text.links[0].0.clone()], "ök");
    assert_eq!(parsed.texts[1].text, "done");
    let Node::List(items) = &parsed.nodes[1] else {
        panic!("{:?}", parsed.nodes);
    };
    assert_eq!(items[0].task, Some(true));
}

#[test]
fn what_cannot_be_drawn_shows_the_markdown_and_anchors_add_nothing() {
    let parsed = body("<p><ruby>x</ruby></p>");
    assert_eq!(
        (parsed.texts.len(), parsed.texts[0].text.as_str()),
        (1, "raw")
    );
    assert!(body("<p><math-renderer>x</math-renderer></p>").needs_github);
    let parsed = body(
        "<ol><li id=\"user-content-fn-1\"><pre>c</pre></li></ol><a id=\"user-content-z\"></a>",
    );
    assert_eq!(parsed.anchors.len(), 2);
    assert_eq!(parsed.texts.len(), 1);
}

#[test]
fn the_caret_takes_the_nearer_boundary() {
    // Two characters of 10 points on one row, then one on the next.
    let position = |index: usize| Some([(0., 0.), (10., 0.), (0., 20.), (10., 20.)][index]);
    assert_eq!(nearer("abc", 0, 4., position), 0);
    assert_eq!(nearer("abc", 0, 6., position), 1);
    assert_eq!(nearer("abc", 1, 19., position), 1);
    assert_eq!(nearer("abc", 3, 0., position), 3);
}

thread_local! {
    static MENU: RefCell<Vec<(bool, Choose)>> = const { RefCell::new(Vec::new()) };
}

type Choose = Box<dyn FnOnce(Option<String>, &mut gpui::App)>;

/// Records whether Copy is enabled, and keeps the completion.
fn menu(
    model: &gh_presentation::menu::Menu,
    _: gpui::Bounds<gpui::Pixels>,
    _: &mut gpui::Window,
    choose: Choose,
    _: &mut gpui::App,
) {
    let gh_presentation::menu::MenuEntry::Item(item) = &model.entries[0] else {
        panic!("one item");
    };
    MENU.with_borrow_mut(|menus| menus.push((item.enabled, choose)));
}

type Opened = Rc<RefCell<Vec<String>>>;

fn open<'a>(
    html: &str,
    cx: &'a mut TestAppContext,
) -> (
    gpui::Entity<ConversationView>,
    Opened,
    &'a mut VisualTestContext,
) {
    let opened: Opened = Default::default();
    let record = opened.clone();
    let sources = [Source {
        id: "a".into(),
        author: "a".into(),
        html: html.into(),
        markdown: String::new(),
        event: None,
    }];
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let open: OpenLink = Rc::new(move |url, _| record.borrow_mut().push(url.to_owned()));
        ConversationView::new(&sources, open, menu, cx)
    });
    cx.run_until_parked();
    (view, opened, cx)
}

/// The window point in the middle of the row, at the start of a byte.
fn at(
    view: &gpui::Entity<ConversationView>,
    cx: &mut VisualTestContext,
    text: usize,
    byte: usize,
) -> Point<gpui::Pixels> {
    view.read_with(cx, |view, _| {
        let registry = view.registry.borrow();
        let placed = &registry[&(0, text)];
        let start = placed.layout.position_for_index(byte).unwrap();
        point(
            start.x + gpui::px(1.),
            start.y + placed.layout.line_height() / 2.,
        )
    })
}

#[gpui::test]
fn a_drag_selects_across_blocks_and_copies(cx: &mut TestAppContext) {
    let (view, _, cx) = open(
        "<p>alpha beta</p><ul><li>gamma</li></ul><pre>delta</pre>",
        cx,
    );
    let (from, to) = (at(&view, cx, 0, 6), at(&view, cx, 2, 3));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.dispatch_action(Copy);
    let copied = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap();
    assert_eq!(copied, "beta\n\ngamma\n\ndel");
}

#[gpui::test]
fn a_double_click_selects_a_word(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<p>alpha beta</p>", cx);
    let position = at(&view, cx, 0, 8);
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_mouse_up(position, MouseButton::Left, Modifiers::none());
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_text()).unwrap(),
        "beta"
    );
}

#[gpui::test]
fn a_click_opens_a_link_and_a_drag_over_it_does_not(cx: &mut TestAppContext) {
    let (view, opened, cx) = open(
        "<p>see <a href=\"https://e.test/x\">the link</a> now</p>",
        cx,
    );
    let (link, end) = (at(&view, cx, 0, 5), at(&view, cx, 0, 14));
    cx.simulate_click(link, Modifiers::none());
    assert_eq!(*opened.borrow(), ["https://e.test/x"]);
    cx.simulate_mouse_down(link, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    let plain = at(&view, cx, 0, 1);
    cx.simulate_click(plain, Modifiers::none());
    assert_eq!(opened.borrow().len(), 1);
}

#[gpui::test]
fn tab_reaches_each_link_and_return_opens_it(cx: &mut TestAppContext) {
    let (view, opened, cx) = open(
        "<p><a href=\"https://e.test/1\">one</a> <a href=\"https://e.test/2\">two</a></p>",
        cx,
    );
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    cx.dispatch_action(Tab);
    cx.dispatch_action(Tab);
    cx.dispatch_action(Press);
    assert_eq!(*opened.borrow(), ["https://e.test/2"]);
}

#[gpui::test]
fn a_right_click_copies_the_selection(cx: &mut TestAppContext) {
    let (view, _, cx) = open("<p>alpha beta</p>", cx);
    let position = at(&view, cx, 0, 8);
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    cx.dispatch_action(SelectAll);
    cx.simulate_mouse_down(position, MouseButton::Right, Modifiers::none());
    let menus = MENU.take();
    let enabled: Vec<_> = menus.iter().map(|(enabled, _)| *enabled).collect();
    assert_eq!(enabled, [false, true]);
    let (_, choose) = menus.into_iter().last().unwrap();
    cx.update(|_, cx| choose(Some("copy".into()), cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("alpha beta"));
}

#[gpui::test]
fn a_click_on_the_summary_row_toggles_and_a_drag_does_not(cx: &mut TestAppContext) {
    let (view, _, cx) = open(
        "<details><summary>the summary</summary><p>x</p></details>",
        cx,
    );
    let (start, end) = (at(&view, cx, 0, 1), at(&view, cx, 0, 8));
    let toggled = |cx: &mut VisualTestContext| view.read_with(cx, |view, _| view.toggled.len());
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    assert_eq!(toggled(cx), 0);
    let past_the_text = point(start.x + gpui::px(300.), start.y);
    cx.simulate_click(past_the_text, Modifiers::none());
    assert_eq!(toggled(cx), 1);
    cx.simulate_click(start, Modifiers::none());
    assert_eq!(toggled(cx), 0);
}

#[gpui::test]
fn keys_scroll_the_list(cx: &mut TestAppContext) {
    let html = "<p>line</p>".repeat(200);
    let (view, _, cx) = open(&html, cx);
    view.update_in(cx, |view, window, cx| window.focus(&view.focus, cx));
    let top = |cx: &mut VisualTestContext| {
        view.read_with(cx, |view, _| -view.list.scroll_px_offset_for_scrollbar().y)
    };
    cx.simulate_keystrokes("down down");
    assert_eq!(top(cx), gpui::px(80.));
    cx.simulate_keystrokes("up");
    assert_eq!(top(cx), gpui::px(40.));
    cx.simulate_keystrokes("pagedown");
    assert!(top(cx) > gpui::px(200.));
    cx.simulate_keystrokes("home");
    assert_eq!(top(cx), gpui::px(0.));
}

#[test]
fn emoji_clusters_and_right_to_left_text_copy_in_logical_order() {
    let bodies = [body(
        "<p>a 👨\u{200d}👩\u{200d}👧 🇬🇷 e\u{301}</p><p>שלום עולם</p><p>مرحبا</p>",
    )];
    assert_eq!(
        everything(&bodies),
        "a 👨\u{200d}👩\u{200d}👧 🇬🇷 e\u{301}\n\nשלום עולם\n\nمرحبا"
    );
    let at = |text, byte| Pos {
        card: 0,
        text,
        byte,
    };
    let selection = Selection {
        anchor: at(1, 0)..at(1, 0),
        head: at(1, "שלום".len()),
    };
    assert_eq!(selection.copied(&bodies, |_, _| true).unwrap(), "שלום");
}

#[test]
fn a_caret_never_lands_inside_a_shaped_cluster() {
    // One family glyph, 20 wide: every byte inside it reports its end.
    let text = "👨\u{200d}👩x";
    let end = "👨\u{200d}👩".len();
    let position = |index: usize| {
        Some(match index {
            0 => (0., 0.),
            i if i <= end => (20., 0.),
            _ => (30., 0.),
        })
    };
    assert_eq!(nearer(text, 0, 14., position), end);
    assert_eq!(nearer(text, 0, 4., position), 0);
    assert_eq!(snap(text, 4, position), end);
    assert_eq!(snap(text, 0, position), 0);
    // GPUI reports one position for a right-to-left run.
    assert_eq!(snap("שלום", 2, |_| Some((0., 0.))), 2);
}

fn source(id: &str, html: &str) -> Source {
    Source {
        id: id.into(),
        author: "a".into(),
        html: html.into(),
        markdown: String::new(),
        event: None,
    }
}

/// Selects in the second of two comments, with a drag that stays active.
fn selecting(cx: &mut TestAppContext) -> (gpui::Entity<ConversationView>, &mut VisualTestContext) {
    let (view, _, cx) = open("<p>old</p>", cx);
    view.update(cx, |view, cx| {
        view.set_sources(
            &[
                source("1", "<p>first</p>"),
                source(
                    "2",
                    "<p>héllo wörld <a href=\"https://e.test\">link</a></p>",
                ),
            ],
            cx,
        )
    });
    cx.run_until_parked();
    let (from, to) = view.read_with(cx, |view, _| {
        let registry = view.registry.borrow();
        let layout = &registry[&(1, 0)].layout;
        let middle = |byte| {
            let start = layout.position_for_index(byte).unwrap();
            point(start.x + gpui::px(1.), start.y + layout.line_height() / 2.)
        };
        (middle(0), middle(13))
    });
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    view.update_in(cx, |view, window, cx| {
        view.step(true, window, cx);
    });
    (view, cx)
}

#[gpui::test]
fn a_refresh_and_an_inserted_comment_keep_the_selection(cx: &mut TestAppContext) {
    let (view, cx) = selecting(cx);
    let second = "<p>héllo wörld <a href=\"https://e.test\">link</a></p>";
    let first = "<p>first</p>";
    for sources in [
        vec![source("1", first), source("2", second)],
        vec![
            source("0", "<p>new</p>"),
            source("1", first),
            source("2", second),
        ],
    ] {
        view.update(cx, |view, cx| view.set_sources(&sources, cx));
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.selected_text().as_deref(), Some("héllo wörld"));
            assert_eq!(view.keyboard.map(|at| at.0), Some(sources.len() - 1));
        });
    }
}

#[gpui::test]
fn a_shorter_body_drops_the_selection_and_the_tab_position(cx: &mut TestAppContext) {
    let (view, cx) = selecting(cx);
    view.update(cx, |view, cx| {
        view.set_sources(&[source("1", "<p>first</p>"), source("2", "<p>é</p>")], cx)
    });
    cx.run_until_parked();
    // The button is still down, and the pointer still moves.
    cx.simulate_mouse_move(
        point(gpui::px(30.), gpui::px(60.)),
        MouseButton::Left,
        Modifiers::none(),
    );
    cx.dispatch_action(Press);
    view.read_with(cx, |view, _| {
        assert_eq!((view.selected_text(), view.keyboard), (None, None));
    });
}

#[test]
fn offsets_inside_a_character_are_rounded() {
    let at = |byte| Pos {
        card: 0,
        text: 0,
        byte,
    };
    let selection = Selection {
        anchor: at(2)..at(2),
        head: at(5),
    };
    assert_eq!(selection.in_text(0, 0, "héllo"), Some(1..5));
    assert_eq!(selection.in_text(0, 0, "é"), Some(2..2));
}

#[gpui::test]
fn only_web_mail_and_fragment_links_open(cx: &mut TestAppContext) {
    let (view, opened, cx) = open("<p>x</p>", cx);
    view.update(cx, |view, cx| {
        for url in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "vscode://x",
            "MAILTO:a@e.test",
        ] {
            view.follow(0, url, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(*opened.borrow(), ["MAILTO:a@e.test"]);
}

#[gpui::test]
fn a_fragment_link_scrolls_to_its_block(cx: &mut TestAppContext) {
    let html = format!(
        "<p>top</p>{}<a id=\"user-content-end\"></a><p>target</p>{}",
        "<p>line</p>".repeat(100),
        "<p>line</p>".repeat(100)
    );
    let (view, _, cx) = open(&html, cx);
    view.update(cx, |view, cx| view.follow(0, "#end", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    view.read_with(cx, |view, _| {
        let registry = view.registry.borrow();
        let top = registry[&(0, 101)].layout.bounds().top();
        let edge = view.list.viewport_bounds().top();
        assert!((top - edge).abs() < gpui::px(20.), "{top:?} {edge:?}");
    });
}

#[test]
fn raised_and_lowered_parts_do_not_read_as_names() {
    let parsed = body("<p>x<sup>2</sup> and H<sub>2</sub>O, 2<sup>n+1</sup> <sup>note</sup></p>");
    assert_eq!(parsed.texts[0].text, "x^2 and H_2O, 2^(n+1) note");
}
