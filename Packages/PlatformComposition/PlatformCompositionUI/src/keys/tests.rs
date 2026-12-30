//! The bindings of the app against what GPUI draws, as on Linux and Windows.

use super::*;
use gh_design_system::{
    GpuiControls, GpuiMenus, MenuPort, TextFieldHandle, TextFieldKind, TextFieldModel,
    TextFieldPort,
    menu::{Menu, MenuEntry, MenuItem},
    root,
};
use gpui::{
    Bounds, Context, FocusHandle, Render, TestAppContext, VisualTestContext, Window, div, point,
    prelude::*, px, size,
};
use settings_feature_core::Pane;
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;

/// A page that records the actions that reach it, with a picker around its content.
struct Page {
    focus: FocusHandle,
    results: FocusHandle,
    field: Option<Box<dyn TextFieldHandle>>,
    /// The dashboard closes on Escape, the pull request window does not.
    dismisses: bool,
    log: Log,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        macro_rules! record {
            ($element:expr, $($action:ident),+) => {{
                let element = $element;
                $(let log = self.log.clone();
                let element = element.on_action(move |_: &$action, _, _| {
                    log.borrow_mut().push(stringify!($action).into());
                });)+
                element
            }};
        }
        let results = div()
            .key_context(PICKER_RESULTS)
            .track_focus(&self.results)
            .size(px(20.));
        let field = self.field.as_ref().map(|field| field.view());
        let picker = record!(
            div().key_context(PICKER).w(px(200.)).h(px(60.)),
            PickerApply,
            PickerCancel,
            PickerDown,
            PickerToggle,
            PickerUp
        );
        let body = if self.dismisses {
            record!(div().size_full(), Dismiss)
        } else {
            div().size_full()
        };
        root(
            body.child(picker.child(results).children(field)),
            &self.focus,
            cx,
        )
    }
}

fn page(
    dismisses: bool,
    cx: &mut TestAppContext,
) -> (Log, gpui::Entity<Page>, &mut VisualTestContext) {
    cx.update(|cx| bind(true, cx));
    let log = Log::default();
    let shared = log.clone();
    let (page, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Page {
            focus,
            results: cx.focus_handle(),
            field: None,
            dismisses,
            log: shared,
        }
    });
    cx.simulate_resize(size(px(400.), px(300.)));
    (log, page, cx)
}

fn choose(keys: &str, cx: &mut VisualTestContext) -> Option<String> {
    let entry = |id: &str| {
        MenuEntry::Item(MenuItem {
            id: id.into(),
            title: id.into(),
            enabled: true,
            checked: false,
            shortcut: None,
        })
    };
    let model = Menu {
        title: "Menu".into(),
        entries: vec![entry("first"), entry("second")],
    };
    let choice = Rc::new(RefCell::new(None));
    let chosen = choice.clone();
    cx.update(|window, cx| {
        let anchor = Bounds::new(point(px(0.), px(80.)), size(px(0.), px(0.)));
        let done = Box::new(move |id| *chosen.borrow_mut() = Some(id));
        GpuiMenus.show_menu(&model, anchor, window, cx, done);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
    let choice = choice.borrow_mut().take();
    choice.expect("the menu closed")
}

#[gpui::test]
fn an_open_menu_gets_its_keys(cx: &mut TestAppContext) {
    let (log, _, cx) = page(true, cx);
    assert_eq!(choose("down enter", cx).as_deref(), Some("first"));
    assert_eq!(choose("down down space", cx).as_deref(), Some("second"));
    assert_eq!(choose("up enter", cx).as_deref(), Some("second"));
    assert_eq!(choose("down up enter", cx).as_deref(), Some("second"));
    assert_eq!(choose("escape", cx), None);
    assert_eq!(*log.borrow(), Vec::<String>::new());
}

#[gpui::test]
fn the_picker_gets_its_keys(cx: &mut TestAppContext) {
    let (log, page, cx) = page(false, cx);
    cx.update(|window, cx| window.focus(&page.read(cx).results.clone(), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes(&format!("up down enter {APPLY} escape"));
    assert_eq!(
        *log.borrow(),
        [
            "PickerUp",
            "PickerDown",
            "PickerToggle",
            "PickerApply",
            "PickerCancel"
        ]
    );
}

#[gpui::test]
fn a_text_field_in_the_picker_gets_its_keys(cx: &mut TestAppContext) {
    let (log, page, cx) = page(false, cx);
    let value = Rc::new(RefCell::new(String::new()));
    let edited = value.clone();
    cx.update(|window, cx| {
        let model = TextFieldModel {
            kind: TextFieldKind::Search,
            label: "Search".into(),
            placeholder: String::new(),
            value: String::new(),
        };
        let edited = Box::new(move |text| *edited.borrow_mut() = text);
        let field = GpuiControls
            .mount_text_field(&model, edited, window, cx)
            .expect("a field");
        window.focus(&field.focus_handle(), cx);
        page.update(cx, |page, cx| {
            page.field = Some(field);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_input("a b");
    assert_eq!(*value.borrow(), "a b");
    cx.simulate_keystrokes("left backspace home delete");
    assert_eq!(*value.borrow(), "b");
    assert_eq!(*log.borrow(), Vec::<String>::new());
    cx.simulate_keystrokes(&format!("{APPLY} escape"));
    assert_eq!(*log.borrow(), ["PickerApply", "PickerCancel"]);
}

/// The drawn sidebar of Settings, which keeps the pane that it asked for.
struct Sidebar {
    focus: FocusHandle,
    pane: Pane,
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let palette = gh_design_system::Palette::for_window(window.appearance(), true);
        let list = settings_feature_ui::sidebar(self.pane, palette, move |pane, cx| {
            view.update(cx, |sidebar, cx| {
                sidebar.pane = pane;
                cx.notify();
            })
            .ok();
        });
        root(div().size_full().child(list), &self.focus, cx)
    }
}

#[gpui::test]
fn the_settings_sidebar_takes_the_keyboard(cx: &mut TestAppContext) {
    cx.update(|cx| bind(true, cx));
    let (sidebar, cx) = cx.add_window_view(|window, cx| {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Sidebar {
            focus,
            pane: Pane::General,
        }
    });
    cx.run_until_parked();
    let mut after = |keys: &str| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        cx.read(|cx| sidebar.read(cx).pane.title())
    };
    // The first Tab reaches the first pane, and Up stops there.
    assert_eq!(after("tab up"), "General");
    assert_eq!(after("down down"), "Notifications");
    assert_eq!(after("up"), "GitHub");
    assert_eq!(after("tab tab enter"), "Diagnostics");
    assert_eq!(after("down"), "Diagnostics");
    assert_eq!(after("shift-tab shift-tab shift-tab space"), "General");
}
