//! The gear of Files changed: how the diff looks, and the files on GitHub.
use super::menus::item;
use super::*;
use gh_design_system::{IconButtonKind, toolbar_icon_button};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use std::{cell::Cell, rc::Rc};

impl Viewer {
    fn diff_menu(&self) -> Menu {
        let all_collapsed = self.state.shown().all_collapsed(&self.sidebar.paths);
        let fold = if all_collapsed {
            item("expand", "Expand all files", false)
        } else {
            item("collapse", "Collapse all files", false)
        };
        Menu {
            title: "Diff settings".into(),
            entries: vec![
                item("unified", "Unified diff", self.style == "unified"),
                item("split", "Split diff", self.style == "split"),
                item("wrap", "Wrap lines", self.wrap),
                MenuEntry::Separator,
                item(
                    "whitespace",
                    "Hide whitespace changes",
                    self.hide_whitespace,
                ),
                item("tests", "Hide test files", self.sidebar.hides_tests()),
                MenuEntry::Separator,
                fold,
                MenuEntry::Separator,
                MenuEntry::Item(MenuItem {
                    id: "viewed".into(),
                    title: "Manage viewed on GitHub".into(),
                    checked: false,
                    enabled: self.state.selected.is_some(),
                    shortcut: None,
                }),
            ],
        }
    }

    /// Applies a choice of the gear. Returns false for a choice that changes nothing here.
    fn choose_diff_setting(&mut self, choice: &str, cx: &mut Context<Self>) -> bool {
        match choice {
            "unified" if self.style != "unified" => self.style = "unified",
            "split" if self.style != "split" => self.style = "split",
            // The diff lays out its own lines again, so its files stay as they are.
            "wrap" => {
                self.wrap = !self.wrap;
                return true;
            }
            "whitespace" => self.hide_whitespace = !self.hide_whitespace,
            "tests" => self.sidebar.set_hide_tests(!self.sidebar.hides_tests()),
            "collapse" | "expand" => {
                // The diff keeps its place, and does not look for a file to open at again.
                if let Some(diff) = &self.native_diff {
                    diff.update(cx, |diff, _| diff.keep_place());
                }
                if choice == "collapse" {
                    self.state.shown_mut().collapse_all();
                } else {
                    self.state.shown_mut().expand_all();
                }
                return true;
            }
            _ => return false,
        }
        self.state.files_version += 1;
        true
    }

    pub(super) fn diff_settings(&self, p: Palette, glass: bool) -> Div {
        let id = self.id;
        let model = self.diff_menu();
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
                                let Some(handle) = crate::commands::handle(id, cx) else {
                                    return;
                                };
                                let mut browser = None;
                                let _ = handle.update(cx, |view, _, cx| {
                                    if view.state.section != Section::Files {
                                        return;
                                    }
                                    if choice == "viewed" {
                                        browser = viewed_url;
                                    } else if view.choose_diff_setting(&choice, cx) {
                                        cx.notify();
                                    }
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
