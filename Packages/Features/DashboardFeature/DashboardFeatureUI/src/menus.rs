use super::{Action, Dashboard, Host};
use gh_design_system::menu::{Menu, MenuEntry, MenuItem};
use gh_settings::{Category, PullRequestSort, RepositorySort, SettingsChange};
use gpui::{App, Context, Div, Window, div, prelude::*};
use std::cell::Cell;
use std::rc::Rc;

type OpenMenu = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuKind {
    Category,
    Repositories,
    Sort,
    More,
}

pub(super) fn category_title(category: Category) -> &'static str {
    match category {
        Category::Authored => "Authored by me",
        Category::ReviewRequested => "Needs my review",
        Category::AllOpen => "All open",
    }
}

impl<H: Host> Dashboard<H> {
    pub(super) fn menu_trigger<E: IntoElement>(
        &self,
        kind: MenuKind,
        cx: &Context<Self>,
        button: impl FnOnce(OpenMenu) -> E,
    ) -> Div {
        let bounds = Rc::new(Cell::new(None));
        let button_bounds = bounds.clone();
        let dashboard = cx.entity().downgrade();
        let host = self.host.clone();
        let open = Rc::new(move |window: &mut Window, cx: &mut App| {
            let Some(anchor) = button_bounds.get() else {
                return;
            };
            let dashboard = dashboard.clone();
            let host = host.clone();
            window.defer(cx, move |window, cx| {
                let Ok(Some(sequence)) = dashboard.update(cx, |dashboard, cx| {
                    if dashboard.menu.is_some() {
                        return None;
                    }
                    dashboard.menu_sequence += 1;
                    dashboard.menu = Some((kind, dashboard.menu_sequence));
                    cx.notify();
                    Some(dashboard.menu_sequence)
                }) else {
                    return;
                };
                let (model, actions) = host.with_data(|data| menu::<H>(kind, data, cx));
                let focus = window.focused(cx);
                let handle = window.window_handle();
                let app = cx.to_async();
                H::menu_port().show_menu(
                    &model,
                    anchor,
                    window,
                    cx,
                    Box::new(move |selected| {
                        app.spawn(async move |app| {
                            app.update(move |cx| {
                                handle
                                    .update(cx, |_, window, cx| {
                                        let still_open = dashboard
                                            .update(cx, |dashboard, cx| {
                                                if dashboard.menu != Some((kind, sequence)) {
                                                    return false;
                                                }
                                                dashboard.close_menu(cx);
                                                true
                                            })
                                            .unwrap_or(false);
                                        if !still_open {
                                            return;
                                        }
                                        if let Some(focus) = focus {
                                            window.focus(&focus, cx);
                                        }
                                        if let Some(action) = selected
                                            .and_then(|id| id.parse::<usize>().ok())
                                            .and_then(|index| actions.into_iter().nth(index))
                                        {
                                            cx.defer(move |cx| host.act(action, cx));
                                        }
                                    })
                                    .ok();
                            });
                        })
                        .detach();
                    }),
                );
            });
        });
        // The wrapper measures the invoking control in GPUI window coordinates.
        div()
            .flex()
            .flex_none()
            .child(button(open))
            .on_children_prepainted(move |children, _, _| bounds.set(children.first().copied()))
    }
}

fn menu<H: Host>(kind: MenuKind, data: super::Data<'_>, cx: &App) -> (Menu, Vec<Action>) {
    let title = match kind {
        MenuKind::Category => "Category",
        MenuKind::Repositories => "Filter repositories",
        MenuKind::Sort => "Sort",
        MenuKind::More => "More",
    };
    let mut menu = Menu {
        title: title.into(),
        entries: Vec::new(),
    };
    let mut actions = Vec::new();
    let settings = data.settings;
    let mut add = |entries: &mut Vec<MenuEntry>, title: String, checked, action| {
        entries.push(MenuEntry::Item(MenuItem {
            id: actions.len().to_string(),
            title,
            enabled: true,
            checked,
            shortcut: None,
        }));
        actions.push(action);
    };
    let change = Action::ChangeSettings;
    let entries = &mut menu.entries;
    match kind {
        MenuKind::Category => {
            for category in [
                Category::Authored,
                Category::ReviewRequested,
                Category::AllOpen,
            ] {
                add(
                    entries,
                    category_title(category).into(),
                    settings.category == category,
                    change(SettingsChange::Category(category)),
                );
            }
        }
        MenuKind::Repositories => {
            add(
                entries,
                "All repositories".into(),
                settings.focus.is_none(),
                change(SettingsChange::Focus(None)),
            );
            for repository in data.dashboard.available_repositories(settings) {
                add(
                    entries,
                    repository.full_name(),
                    settings.focus.as_ref() == Some(&repository.id()),
                    change(SettingsChange::Focus(Some(repository))),
                );
            }
        }
        MenuKind::Sort => {
            entries.push(MenuEntry::Section("Pull requests".into()));
            for (sort, title) in [
                (PullRequestSort::CreatedNewestFirst, "Newest created"),
                (PullRequestSort::CreatedOldestFirst, "Oldest created"),
                (PullRequestSort::Title, "Title"),
            ] {
                add(
                    entries,
                    title.into(),
                    settings.pull_request_sort == sort,
                    change(SettingsChange::PullRequestSort(sort)),
                );
            }
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Section("Repositories".into()));
            for (sort, title) in [
                (RepositorySort::ModifiedNewestFirst, "Recently updated"),
                (
                    RepositorySort::ModifiedOldestFirst,
                    "Least recently updated",
                ),
                (RepositorySort::NameAscending, "Repository name A–Z"),
                (RepositorySort::NameDescending, "Repository name Z–A"),
                (RepositorySort::TeamAscending, "Owner A–Z"),
                (RepositorySort::TeamDescending, "Owner Z–A"),
            ] {
                add(
                    entries,
                    title.into(),
                    settings.repository_sort == sort,
                    change(SettingsChange::RepositorySort(sort)),
                );
            }
        }
        MenuKind::More => {
            add(entries, "Refresh".into(), false, Action::Refresh);
            if H::has_update(cx) {
                add(entries, "Update…".into(), false, Action::OpenUpdate);
            }
            add(entries, "Settings…".into(), false, Action::OpenSettings);
            add(entries, "Quit GHOrchestrator".into(), false, Action::Quit);
        }
    }
    (menu, actions)
}
