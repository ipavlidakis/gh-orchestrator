//! The gear of Files changed: one or two columns, and the files on GitHub.
use super::*;
use gh_design_system::{IconButtonKind, toolbar_icon_button};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use std::{cell::Cell, rc::Rc};

impl Viewer {
    pub(super) fn diff_settings(&self, p: Palette, glass: bool) -> Div {
        let id = self.id;
        let mut model = Menu {
            title: "Diff settings".into(),
            entries: [
                ("unified", "Unified diff", self.style == "unified"),
                ("split", "Split diff", self.style == "split"),
            ]
            .into_iter()
            .map(|(id, title, checked)| {
                MenuEntry::Item(MenuItem {
                    id: id.into(),
                    title: title.into(),
                    checked,
                    enabled: true,
                    shortcut: None,
                })
            })
            .collect(),
        };
        model.entries.extend([
            MenuEntry::Separator,
            MenuEntry::Item(MenuItem {
                id: "viewed".into(),
                title: "Manage viewed on GitHub".into(),
                checked: false,
                enabled: self.state.selected.is_some(),
                shortcut: None,
            }),
        ]);
        let viewed_url = self.state.selected.as_ref().map(|selection| {
            (self.host.digest)(&selection.path).map_or_else(
                || self.state.link.canonical_url(Section::Files),
                |digest| self.state.link.github_file_url(&digest),
            )
        });
        let anchor = Rc::new(Cell::new(None));
        let layout = anchor.clone();
        div()
            .relative()
            .child(toolbar_icon_button(
                "viewer-diff-settings",
                "Diff settings",
                "gearshape",
                IconButtonKind::Menu,
                self.toolbar_outline(glass, false, 0),
                p,
                move |window, cx| {
                    if let Some(anchor) = anchor.get() {
                        let viewed_url = viewed_url.clone();
                        (commands(cx).show_menu)(
                            &model,
                            anchor,
                            window,
                            Box::new(move |choice, cx| {
                                let Some(choice) = choice else { return };
                                let mut browser = None;
                                update(id, cx, |view| {
                                    if view.state.section != Section::Files {
                                        return;
                                    }
                                    match choice.as_str() {
                                        "unified" if view.style != "unified" => {
                                            view.style = "unified"
                                        }
                                        "split" if view.style != "split" => view.style = "split",
                                        "viewed" => {
                                            browser = viewed_url;
                                            return;
                                        }
                                        _ => return,
                                    }
                                    view.state.files_version += 1;
                                });
                                if let Some(url) = browser {
                                    open_browser(&url, cx);
                                }
                            }),
                            cx,
                        );
                    }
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
