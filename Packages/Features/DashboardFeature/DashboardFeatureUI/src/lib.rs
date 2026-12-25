#![forbid(unsafe_code)]

mod pull_request;

use account_feature_core::{AccountAction, BackendStatus};
use account_feature_ui::auth_panel;
use dashboard_feature_core::DashboardState;
use gh_design_system::*;
use gh_models::dashboard::{
    BackendFailure, CheckState, CheckVerdict, DashboardStatus, Mergeability, PullRequestAddress,
    ReviewVerdict,
};
use gh_settings::{Category, PullRequestSort, RepositorySort, Settings, SettingsChange};
use gpui::{App, Context, Div, FocusHandle, Role, Window, div, prelude::*, px};
use pull_request::pull_request;
use std::{cmp::Ordering, collections::BTreeSet};

gpui::actions!(gh_frontend, [Dismiss]);

/// Borrowed dashboard inputs from the host's current presentation state.
pub struct Data<'a> {
    pub dashboard: &'a DashboardState,
    pub settings: &'a Settings,
    pub backend: &'a BackendStatus,
    pub account: Option<&'a str>,
    pub expanded_checks: Option<(&'a PullRequestAddress, &'a CheckState)>,
    pub graphql_remaining: Option<u32>,
}

#[derive(Clone)]
pub enum Action {
    ChangeSettings(SettingsChange),
    Refresh,
    OpenSettings,
    OpenUpdate,
    OpenPullRequest(PullRequestAddress),
    ToggleChecks(PullRequestAddress),
    OpenReviewComments(PullRequestAddress),
    OpenGitHub(String),
}

/// Connects dashboard controls to the host without giving the view transport or native handles.
pub trait Host: Clone + 'static {
    fn with_data<T>(&self, render: impl FnOnce(Data<'_>) -> T) -> T;
    fn act(&self, action: Action, cx: &mut App);
    fn account(&self, action: AccountAction, cx: &mut App);
    fn palette() -> Palette;
    fn compare_names(left: &str, right: &str) -> Ordering;
    fn failure(error: &BackendFailure) -> String;
    fn now_ms() -> i64;
    fn has_update(cx: &App) -> bool;
    fn resize(&self, height: f32, window: &mut Window, cx: &mut App);
    fn dismiss(&self, cx: &mut App);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Category,
    Repositories,
    Sort,
    More,
}

pub struct Dashboard<H> {
    host: H,
    focus: FocusHandle,
    menu: Option<Menu>,
    collapsed: BTreeSet<String>,
}

impl<H: Host> Dashboard<H> {
    pub fn new(focus: FocusHandle, host: H) -> Self {
        Self {
            host,
            focus,
            menu: None,
            collapsed: BTreeSet::new(),
        }
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    pub fn reset_focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    fn action(
        &self,
        id: &'static str,
        title: &'static str,
        p: Palette,
        action: Action,
    ) -> gpui::Stateful<Div> {
        let host = self.host.clone();
        control(id, title, p, move |cx| host.act(action.clone(), cx))
    }

    fn header(&self, data: &Data<'_>, p: Palette, cx: &Context<Self>) -> Div {
        let category = match data.settings.category {
            Category::Authored => "Authored by me",
            Category::ReviewRequested => "Needs my review",
        };
        let button = |id, label: String, menu, symbol, tint| {
            let view = cx.entity().downgrade();
            let action = move |cx: &mut App| {
                view.update(cx, |dashboard, cx| {
                    dashboard.menu = (dashboard.menu != Some(menu)).then_some(menu);
                    cx.notify();
                })
                .ok();
            };
            let control = if let Some(symbol) = symbol {
                icon_control(id, label.into(), symbol, tint, p, action)
            } else {
                control(id, label, p, action)
            };
            toggled(control, self.menu == Some(menu), Role::Button)
        };
        let count = data.dashboard.visible_rows(data.settings).len();
        let category_label = if data.dashboard.has_snapshot() {
            format!("{category}   {count}")
        } else {
            category.to_owned()
        };
        let focus = data.settings.focus.clone();
        column()
            .w_full()
            .px(px(14.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                row()
                    .child(mark())
                    .child(button(
                        "category",
                        category_label,
                        Menu::Category,
                        None,
                        p.foreground,
                    ))
                    .child(div().flex_1())
                    .child(button(
                        "filter",
                        "Filter repositories".into(),
                        Menu::Repositories,
                        Some("line.3.horizontal.decrease"),
                        if focus.is_some() {
                            p.accent
                        } else {
                            p.foreground
                        },
                    ))
                    .child(button(
                        "sort",
                        "Sort".into(),
                        Menu::Sort,
                        Some("arrow.up.arrow.down"),
                        p.foreground,
                    ))
                    .child(button(
                        "more",
                        "More".into(),
                        Menu::More,
                        Some("ellipsis.circle"),
                        p.foreground,
                    )),
            )
            .when_some(focus, |header, focus| {
                header.child(
                    row()
                        .child(label(format!("Filtered to {focus}"), 11.5, p.secondary))
                        .child(self.action(
                            "clear-filter",
                            "Clear",
                            p,
                            Action::ChangeSettings(SettingsChange::Focus(None)),
                        )),
                )
            })
            .when_some(self.menu, |header, menu| {
                header.child(self.menu(data, menu, p, cx))
            })
    }

    fn menu(
        &self,
        data: &Data<'_>,
        menu: Menu,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let settings = data.settings;
        let view = cx.entity().downgrade();
        let host = self.host.clone();
        let choice = move |id: String, title: String, is_selected, change: SettingsChange| {
            let view = view.clone();
            let host = host.clone();
            toggled(
                control(id, title, p, move |cx| {
                    view.update(cx, |dashboard, cx| dashboard.close_menu(cx))
                        .ok();
                    host.act(Action::ChangeSettings(change.clone()), cx);
                })
                .when(is_selected, |button| {
                    button.bg(p.accent.opacity(0.12)).text_color(p.accent)
                }),
                is_selected,
                Role::RadioButton,
            )
        };
        let menu_card = card(p)
            .id("dashboard-menu")
            .max_h(px(175.))
            .overflow_y_scroll();
        match menu {
            Menu::Category => menu_card.children(
                [
                    (Category::Authored, "Authored by me"),
                    (Category::ReviewRequested, "Needs my review"),
                ]
                .into_iter()
                .map(|(category, title)| {
                    choice(
                        title.into(),
                        title.into(),
                        settings.category == category,
                        SettingsChange::Category(category),
                    )
                }),
            ),
            Menu::Repositories => menu_card
                .child(choice(
                    "all-repositories".into(),
                    "All repositories".into(),
                    settings.focus.is_none(),
                    SettingsChange::Focus(None),
                ))
                .children(
                    data.dashboard
                        .available_repositories(data.settings)
                        .into_iter()
                        .map(|repo| {
                            choice(
                                repo.id(),
                                repo.full_name(),
                                settings.focus.as_ref() == Some(&repo.id()),
                                SettingsChange::Focus(Some(repo)),
                            )
                        }),
                ),
            Menu::Sort => menu_card
                .child(label("Pull requests", 11.5, p.secondary))
                .children(
                    [
                        (PullRequestSort::CreatedNewestFirst, "Newest created"),
                        (PullRequestSort::CreatedOldestFirst, "Oldest created"),
                        (PullRequestSort::Title, "Title"),
                    ]
                    .into_iter()
                    .map(|(sort, title)| {
                        choice(
                            title.into(),
                            title.into(),
                            settings.pull_request_sort == sort,
                            SettingsChange::PullRequestSort(sort),
                        )
                    }),
                )
                .child(label("Repositories", 11.5, p.secondary))
                .children(
                    [
                        (RepositorySort::ModifiedNewestFirst, "Recently updated"),
                        (
                            RepositorySort::ModifiedOldestFirst,
                            "Least recently updated",
                        ),
                        (RepositorySort::NameAscending, "Repository name A–Z"),
                        (RepositorySort::NameDescending, "Repository name Z–A"),
                        (RepositorySort::TeamAscending, "Owner A–Z"),
                        (RepositorySort::TeamDescending, "Owner Z–A"),
                    ]
                    .into_iter()
                    .map(|(sort, title)| {
                        choice(
                            title.into(),
                            title.into(),
                            settings.repository_sort == sort,
                            SettingsChange::RepositorySort(sort),
                        )
                    }),
                ),
            Menu::More => menu_card
                .child({
                    let view = cx.entity().downgrade();
                    let host = self.host.clone();
                    control("refresh", "Refresh", p, move |cx| {
                        view.update(cx, |dashboard, cx| dashboard.close_menu(cx))
                            .ok();
                        host.act(Action::Refresh, cx);
                    })
                })
                .when(H::has_update(cx), |menu| {
                    menu.child(self.action("update", "Update…", p, Action::OpenUpdate))
                })
                .child(self.action("settings", "Settings…", p, Action::OpenSettings))
                .child(control("quit", "Quit GHOrchestrator", p, |cx| cx.quit())),
        }
    }

    fn listing(&self, data: &Data<'_>, p: Palette, cx: &Context<Self>) -> Div {
        let sections = data
            .dashboard
            .visible_sections_with(data.settings, H::compare_names);
        let empty = sections.is_empty();
        let warning = match data.dashboard.status() {
            DashboardStatus::Loading => Some(("Refreshing pull requests…".into(), p.secondary)),
            DashboardStatus::Failed(error) => {
                let text = if data.dashboard.has_snapshot() {
                    format!("Showing last successful results. {}", H::failure(error))
                } else {
                    H::failure(error)
                };
                Some((text, p.warning))
            }
            DashboardStatus::Fresh { warnings } if !warnings.is_empty() => Some((
                format!(
                    "Some pull request details are unavailable. {}",
                    warnings[0].message
                ),
                p.warning,
            )),
            _ => None,
        };
        column()
            .px(px(12.))
            .py(px(12.))
            .when_some(warning, |body, (message, color)| {
                body.child(row().child(label(message, 12.5, color).flex_1()).when(
                    matches!(data.dashboard.status(), DashboardStatus::Failed(_)),
                    |row| row.child(self.action("retry-dashboard", "Retry", p, Action::Refresh)),
                ))
            })
            .when_some(
                auth_panel(
                    data.backend,
                    data.account,
                    p,
                    false,
                    {
                        let host = self.host.clone();
                        move |action, cx| host.account(action, cx)
                    },
                    H::failure,
                ),
                |body, panel| body.child(panel),
            )
            .when(empty && data.dashboard.has_snapshot(), |body| {
                body.child(label(
                    if data.settings.focus.is_some() {
                        "No pull requests in this repository."
                    } else {
                        "No pull requests in this category."
                    },
                    12.5,
                    p.secondary,
                ))
            })
            .children(sections.into_iter().map(|section| {
                let repo = section.repository.id();
                let is_collapsed = self.collapsed.contains(&repo);
                let view = cx.entity().downgrade();
                let name = section.repository.full_name();
                let expanded = data.expanded_checks;
                column()
                    .id(repo.clone())
                    .child(
                        control(
                            "section-name",
                            format!("{name}   {}", section.rows.len()),
                            p,
                            move |cx| {
                                view.update(cx, |dashboard, cx| {
                                    if !dashboard.collapsed.remove(&repo) {
                                        dashboard.collapsed.insert(repo.clone());
                                    }
                                    cx.notify();
                                })
                                .ok();
                            },
                        )
                        .justify_start(),
                    )
                    .when(!is_collapsed, |group| {
                        group.children(section.rows.into_iter().map(|row| {
                            pull_request::<H>(
                                self.host.clone(),
                                row,
                                expanded
                                    .filter(|(address, _)| *address == &row.address)
                                    .map(|(_, checks)| checks),
                                p,
                            )
                        }))
                    })
            }))
    }

    fn footer(&self, data: &Data<'_>, p: Palette) -> Div {
        let rows = data.dashboard.visible_rows(data.settings);
        let failing = rows
            .iter()
            .filter(|row| row.verdict == CheckVerdict::Failed)
            .count();
        let ready = rows
            .iter()
            .filter(|row| {
                !row.is_draft
                    && row.review == ReviewVerdict::Approved
                    && row.verdict == CheckVerdict::Passed
                    && row.mergeability == Mergeability::Mergeable
            })
            .count();
        let count = format!(
            "{} open   ·   {failing} failing   ·   {ready} ready",
            rows.len()
        );
        row()
            .h(px(39.))
            .px(px(14.))
            .border_t_1()
            .border_color(p.border)
            .child(label(count, 11.5, p.secondary).flex_1())
            .when_some(data.graphql_remaining, |footer, remaining| {
                footer.child(label(format!("{remaining} points left"), 11.5, p.secondary))
            })
    }
}

impl<H: Host> gpui::Render for Dashboard<H> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = H::palette();
        let background = if p.solid {
            p.background
        } else {
            p.background.opacity(0.96)
        };
        let content = self.host.with_data(|data| {
            column()
                .gap_0()
                .flex_none()
                .child(self.header(&data, p, cx))
                .child(div().h(px(1.)).bg(p.border))
                .child(self.listing(&data, p, cx))
                .when(data.dashboard.has_snapshot(), |content| {
                    content.child(self.footer(&data, p))
                })
        });
        let host = self.host.clone();
        root(
            column()
                .gap_0()
                .size_full()
                .rounded(px(12.))
                .bg(background)
                .text_color(p.foreground)
                .text_size(px(12.5))
                .child(content)
                .on_children_prepainted(move |bounds, window, _| {
                    if let Some(bounds) = bounds.first() {
                        let height: f32 = bounds.size.height.into();
                        let host = host.clone();
                        window.on_next_frame(move |window, cx| host.resize(height, window, cx));
                    }
                }),
            &self.focus,
            cx,
        )
        .overflow_y_scroll()
        .on_action(cx.listener(|view, _: &Dismiss, _, cx| {
            let host = view.host.clone();
            cx.defer(move |cx| host.dismiss(cx));
        }))
    }
}
