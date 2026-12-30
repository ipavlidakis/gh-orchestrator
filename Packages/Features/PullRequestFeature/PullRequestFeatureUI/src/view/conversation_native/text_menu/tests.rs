use super::super::{ConversationView, OpenLink, model::Source};
use super::short;
use crate::commands::Commands;
use crate::host::{NativeHost, TextServices, drawn_host};
use gh_presentation::menu::{Menu, MenuEntry};
use gpui::{App, Bounds, Modifiers, MouseButton, Pixels, TestAppContext, Window, point, px};
use std::{cell::RefCell, rc::Rc};

type Choose = Box<dyn FnOnce(Option<String>, &mut App)>;

thread_local! {
    static SHOWN: RefCell<Vec<(Vec<String>, Choose)>> = const { RefCell::new(Vec::new()) };
    static SERVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn menu(model: &Menu, _: Bounds<Pixels>, _: &mut Window, choose: Choose, _: &mut App) {
    let titles = model.entries.iter().filter_map(|entry| match entry {
        MenuEntry::Item(item) => Some(item.title.clone()),
        _ => None,
    });
    SHOWN.with_borrow_mut(|shown| shown.push((titles.collect(), choose)));
}

/// Right-clicks the start of the first text of one comment.
fn right_click(services: Option<TextServices>, cx: &mut TestAppContext) -> (Vec<String>, Choose) {
    cx.update(|cx| {
        cx.set_global(Commands {
            native_host: NativeHost {
                text_services: services,
                ..drawn_host()
            },
            ..crate::view::native_diff::tests::test_commands()
        })
    });
    let sources = [Source {
        id: "a".into(),
        author: "a".into(),
        html: "<p><a href=\"https://e.test/x\">alpha</a> beta</p>".into(),
        ..Default::default()
    }];
    let (view, cx) = cx.add_window_view(move |_, cx| {
        let open: OpenLink = Rc::new(|_, _| {});
        ConversationView::new(&sources, open, menu, cx)
    });
    cx.run_until_parked();
    let at = view.read_with(cx, |view, _| {
        let placed = &view.registry.borrow()[&(0, 0)];
        let start = placed.layout.position_for_index(1).unwrap();
        point(start.x + px(1.), start.y + placed.layout.line_height() / 2.)
    });
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    SHOWN.take().pop().unwrap()
}

#[gpui::test]
fn a_link_offers_its_address(cx: &mut TestAppContext) {
    let (titles, choose) = right_click(None, cx);
    assert_eq!(titles, ["Open Link", "Copy Link", "Copy"]);
    cx.update(|cx| choose(Some("copy-link".into()), cx));
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("https://e.test/x"));
}

#[gpui::test]
fn a_system_with_text_services_takes_the_word_under_the_pointer(cx: &mut TestAppContext) {
    let services = TextServices {
        look_up: |_, text, _| SERVED.with_borrow_mut(|all| all.push(format!("look up {text}"))),
        share: |_, text, _| SERVED.with_borrow_mut(|all| all.push(format!("share {text}"))),
        speak: |text| SERVED.with_borrow_mut(|all| all.push(format!("speak {text}"))),
        stop_speaking: || {},
        speaking: || false,
    };
    let (titles, mut choose) = right_click(Some(services), cx);
    assert_eq!(
        titles,
        [
            "Open Link",
            "Copy Link",
            "Look Up “alpha”",
            "Copy",
            "Share…",
            "Start Speaking",
            "Stop Speaking"
        ]
    );
    // The app answers a menu outside of any update of the window, as here.
    for choice in ["look-up", "share", "speak"] {
        cx.update(|cx| choose(Some(choice.into()), cx));
        choose = right_click(Some(services), cx).1;
    }
    SERVED.with_borrow(|all| assert_eq!(all, &["look up alpha", "share alpha", "speak alpha"]));
}

#[test]
fn a_long_selection_is_cut_between_characters() {
    assert_eq!(short("one\n\ttwo"), "one two");
    assert_eq!(short(&"é".repeat(30)), format!("{}…", "é".repeat(25)));
}
