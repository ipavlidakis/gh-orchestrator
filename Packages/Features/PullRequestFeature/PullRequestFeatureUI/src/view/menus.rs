//! An icon button that opens a native menu below itself.
use super::*;
use gh_design_system::{IconButtonKind, icon_button_with_kind};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use std::{cell::Cell, rc::Rc};

pub(super) struct MenuButton {
    pub id: &'static str,
    pub title: &'static str,
    pub symbol: &'static str,
    pub enabled: bool,
    pub entries: Vec<MenuEntry>,
}

pub(super) fn item(id: impl Into<String>, title: impl Into<String>, checked: bool) -> MenuEntry {
    MenuEntry::Item(MenuItem {
        id: id.into(),
        title: title.into(),
        checked,
        enabled: true,
        shortcut: None,
    })
}

impl Viewer {
    pub(super) fn menu_button(
        &self,
        menu: MenuButton,
        p: Palette,
        choose: fn(&mut Viewer, &str),
    ) -> Div {
        let id = self.id;
        let model = Menu {
            title: menu.title.into(),
            entries: menu.entries,
        };
        let anchor = Rc::new(Cell::new(None));
        let layout = anchor.clone();
        div()
            .relative()
            .child(icon_button_with_kind(
                menu.id,
                menu.title,
                menu.symbol,
                IconButtonKind::Menu,
                menu.enabled,
                p,
                move |window, cx| {
                    let Some(anchor) = anchor.get() else { return };
                    let complete = move |choice: Option<String>, cx: &mut App| {
                        if let Some(choice) = choice {
                            update(id, cx, |view| choose(view, &choice));
                        }
                    };
                    (commands(cx).show_menu)(&model, anchor, window, Box::new(complete), cx);
                },
            ))
            .child(
                canvas(
                    move |bounds, _, _| layout.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    }
}
