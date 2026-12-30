use super::*;
use crate::{Tab, root};
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use std::{cell::RefCell, rc::Rc};

struct Page {
    focus: FocusHandle,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = div()
            .id("button")
            .absolute()
            .left(px(200.))
            .top(px(200.))
            .size(px(20.));
        let button = crate::tooltip(button, "Filters".into(), Palette::new(false, true));
        root(div().size_full().child(button), &self.focus, cx)
    }
}

type Choices = Rc<RefCell<Vec<Option<String>>>>;

fn item(id: &str, title: &str, enabled: bool) -> MenuEntry {
    MenuEntry::Item(MenuItem {
        id: id.into(),
        title: title.into(),
        enabled,
        checked: id == "quit",
        shortcut: None,
    })
}

fn page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
    cx.update(|cx| {
        bind_menu_keys(cx);
        cx.bind_keys([KeyBinding::new("tab", Tab, None)]);
    });
    let (page, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Page { focus }
    });
    cx.simulate_resize(size(px(400.), px(300.)));
    (page, cx)
}

fn show(anchor: Bounds<Pixels>, entries: Vec<MenuEntry>, cx: &mut VisualTestContext) -> Choices {
    let choices = Choices::default();
    let chosen = choices.clone();
    let model = Menu {
        title: "Menu".into(),
        entries,
    };
    cx.update(|window, cx| {
        let done = Box::new(move |choice| chosen.borrow_mut().push(choice));
        GpuiMenus.show_menu(&model, anchor, window, cx, done);
    });
    cx.run_until_parked();
    choices
}

fn entries() -> Vec<MenuEntry> {
    vec![
        MenuEntry::Section("Section".into()),
        item("refresh", "Refresh", true),
        MenuEntry::Separator,
        item("update", "Update", false),
        item("settings", "Settings", true),
        item("quit", "Quit", true),
    ]
}

fn at(x: f32, y: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(0.), px(0.)))
}

fn assert_opener_focused(page: &Entity<Page>, cx: &mut VisualTestContext) {
    let focused = cx.update(|window, cx| page.read(cx).focus.is_focused(window));
    assert!(focused);
}

#[gpui::test]
fn the_keyboard_chooses_and_the_focus_returns(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    for (keys, choice) in [
        ("down enter", "refresh"),
        // The disabled item is passed over.
        ("down down enter", "settings"),
        ("up enter", "quit"),
        ("end home space", "refresh"),
        ("s e enter", "settings"),
    ] {
        let choices = show(at(10., 10.), entries(), cx);
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(*choices.borrow(), [Some(choice.to_owned())], "{keys}");
        assert_opener_focused(&page, cx);
    }
}

#[gpui::test]
fn dismissals_complete_once_with_nothing(cx: &mut TestAppContext) {
    let (page, cx) = page(cx);
    for keys in ["escape", "tab"] {
        let choices = show(at(10., 10.), entries(), cx);
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(*choices.borrow(), [None], "{keys}");
        assert_opener_focused(&page, cx);
    }
    let choices = show(at(10., 10.), entries(), cx);
    cx.simulate_click(point(px(390.), px(290.)), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*choices.borrow(), [None]);

    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let first = show(at(10., 10.), entries(), cx);
    let second = show(at(10., 10.), entries(), cx);
    assert_eq!((first.borrow().len(), second.borrow().len()), (1, 0));
    cx.deactivate_window();
    cx.run_until_parked();
    assert_eq!(*second.borrow(), [None]);

    let choices = show(at(10., 10.), entries(), cx);
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert_eq!(*choices.borrow(), [None]);
}

#[gpui::test]
fn a_long_menu_at_a_corner_stays_inside_and_scrolls(cx: &mut TestAppContext) {
    let (_, cx) = page(cx);
    let many = (0..40)
        .map(|number| item(&number.to_string(), &format!("Row {number}"), true))
        .collect();
    let choices = show(at(395., 295.), many, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    let (menu, row) = cx.update(|window, cx| {
        let id = window.window_handle().window_id();
        let menu = cx.global::<Menus>().open[&id].read(cx);
        let last = menu.scroll.bounds_for_item(39).unwrap();
        let shift = menu.scroll.offset();
        (
            menu.scroll.bounds(),
            Bounds::new(last.origin + shift, last.size),
        )
    });
    assert!(
        menu.left() >= px(0.) && menu.right() <= px(400.),
        "{menu:?}"
    );
    assert!(
        menu.top() >= px(0.) && menu.bottom() <= px(300.),
        "{menu:?}"
    );
    assert!(
        row.top() >= menu.top() && row.bottom() <= menu.bottom(),
        "{row:?} {menu:?}"
    );
    cx.simulate_click(row.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*choices.borrow(), [Some("39".to_owned())]);
}

#[gpui::test]
fn a_space_in_a_search_chooses_nothing(cx: &mut TestAppContext) {
    let (_, cx) = page(cx);
    let entries = vec![item("one", "New one", true), item("two", "New two", true)];
    let choices = show(at(10., 10.), entries, cx);
    cx.simulate_keystrokes("n e w space");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
    });
    cx.run_until_parked();
    assert!(choices.borrow().is_empty(), "{:?}", choices.borrow());
    cx.simulate_keystrokes("t enter");
    cx.run_until_parked();
    assert_eq!(*choices.borrow(), [Some("two".to_owned())]);
}

gpui::actions!(gh_menu_tests, [Below]);

#[gpui::test]
fn shortcuts_of_the_window_do_not_act_below_an_open_menu(cx: &mut TestAppContext) {
    let (_, cx) = page(cx);
    let acted = Rc::new(RefCell::new(0));
    let count = acted.clone();
    cx.update(|_, cx| {
        cx.bind_keys([KeyBinding::new("ctrl-r", Below, None)]);
        cx.on_action(move |_: &Below, _| *count.borrow_mut() += 1);
    });
    let choices = show(at(10., 10.), entries(), cx);
    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(*acted.borrow(), 0);
    cx.simulate_keystrokes("escape ctrl-r");
    cx.run_until_parked();
    assert_eq!((*acted.borrow(), choices.borrow().len()), (1, 1));
}

#[gpui::test]
fn a_resize_or_a_closed_window_dismisses_outside_an_update(cx: &mut TestAppContext) {
    let (_, cx) = page(cx);
    let choices = show(at(10., 10.), entries(), cx);
    cx.simulate_resize(size(px(300.), px(300.)));
    cx.run_until_parked();
    assert_eq!(*choices.borrow(), [None]);

    // An owner that updates the app from its completion must not be inside one.
    let done = Rc::new(RefCell::new(false));
    let ran = done.clone();
    let app = cx.to_async();
    let model = Menu {
        title: "Menu".into(),
        entries: entries(),
    };
    cx.update(|window, cx| {
        let completion = Box::new(move |_| app.update(|_| *ran.borrow_mut() = true));
        GpuiMenus.show_menu(&model, at(10., 10.), window, cx, completion);
    });
    cx.run_until_parked();
    cx.update(|window, _| window.remove_window());
    cx.run_until_parked();
    assert!(*done.borrow());
}

#[test]
fn a_shortcut_hint_uses_the_names_of_this_system() {
    let shortcut = MenuShortcut {
        key: "r".into(),
        command: true,
        shift: true,
        option: false,
        control: false,
    };
    assert_eq!(shortcut_hint(&shortcut), "Ctrl+Shift+R");
}

#[gpui::test]
fn an_open_menu_hides_the_tooltip(cx: &mut TestAppContext) {
    let (_, cx) = page(cx);
    cx.simulate_mouse_move(point(px(210.), px(210.)), None, Modifiers::none());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert!(cx.debug_bounds("gh-tooltip").is_some());

    show(at(200., 200.), entries(), cx);
    assert!(cx.debug_bounds("gh-tooltip").is_none());
}
