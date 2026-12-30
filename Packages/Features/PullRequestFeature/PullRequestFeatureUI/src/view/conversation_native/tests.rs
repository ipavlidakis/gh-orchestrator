use super::{
    model::{Body, Node, Source},
    select::{Pos, Selection, nearer},
    *,
};
use gpui::{Modifiers, MouseDownEvent, Point, TestAppContext, VisualTestContext, point};
use std::{cell::RefCell, rc::Rc};

fn body(html: &str) -> Body {
    Body::new(&Source {
        author: "a".into(),
        html: html.into(),
        markdown: "raw".into(),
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
        assert_eq!(selection.in_text(0, 1, 4), Some(0..4));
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
        author: "a".into(),
        html: html.into(),
        markdown: String::new(),
    }];
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let open: OpenLink = Rc::new(move |url, _| record.borrow_mut().push(url.to_owned()));
        ConversationView::new(&sources, open, cx)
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
        let placed = registry.iter().find(|placed| placed.text == text).unwrap();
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
