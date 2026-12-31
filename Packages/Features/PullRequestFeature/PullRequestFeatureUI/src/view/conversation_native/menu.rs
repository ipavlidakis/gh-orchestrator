//! The "…" menu of a comment: copy its link, or delete it if the person can.

use super::render::Painter;
use crate::view::delete;
use gh_design_system::icon_button;
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use gpui::{AnyElement, App, Bounds, Pixels, SharedString, Window, canvas, div, prelude::*};
use std::{cell::Cell, rc::Rc};

pub(super) fn button(painter: &mut Painter<'_, '_>, comment: &str) -> Option<AnyElement> {
    let answers = &painter.view.answers;
    let menu = answers.menus.get(comment)?;
    let (p, viewer) = (painter.p, answers.viewer);
    let key = |part: &str| SharedString::from(format!("viewer-comment-{part}:{comment}"));
    if menu.deleting {
        let name = "Deleting comment…";
        return Some(crate::view::write_progress(
            key("deleting"),
            name,
            menu.unconfirmed,
            p,
        ));
    }
    let (show, url, comment) = (painter.view.menu, menu.url.clone(), comment.to_owned());
    let (idle, can_delete) = (answers.idle, menu.can_delete);
    // The menu opens at the button, which only the last frame knows.
    let place = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let anchor = place.clone();
    let open = move |window: &mut Window, cx: &mut App| {
        let item = |id: &str, title: &str, enabled| {
            MenuEntry::Item(MenuItem {
                id: id.into(),
                title: title.into(),
                checked: false,
                enabled,
                shortcut: None,
            })
        };
        let copy = url.is_some().then(|| item("copy", "Copy link", true));
        let delete = can_delete.then(|| item("delete", "Delete", idle));
        let model = Menu {
            title: "Comment actions".into(),
            entries: copy.into_iter().chain(delete).collect(),
        };
        let (url, comment) = (url.clone(), comment.clone());
        let complete = move |choice: Option<String>, cx: &mut App| match choice.as_deref() {
            Some("copy") => {
                if let Some(url) = url {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
                }
            }
            Some("delete") => delete::request(viewer, comment, cx),
            _ => {}
        };
        show(&model, anchor.get(), window, Box::new(complete), cx);
    };
    let measure = canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {});
    let button = icon_button(
        key("actions"),
        "Comment actions",
        "ellipsis",
        idle || menu.url.is_some(),
        p,
        open,
    );
    Some(
        super::slots::tabbed(
            div()
                .relative()
                .child(measure.absolute().size_full())
                .child(button),
        )
        .into_any_element(),
    )
}
