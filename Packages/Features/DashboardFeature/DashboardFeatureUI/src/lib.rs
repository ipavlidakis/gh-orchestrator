#![forbid(unsafe_code)]

mod menus;
mod pull_request;
mod render;
mod toolbar;

use account_feature_core::{BackendStatus, GitHubCliFailure};
use account_feature_ui::auth_panel;
use dashboard_feature_core::DashboardState;
use gh_design_system::*;
use gh_models::dashboard::{
    BackendFailure, CheckVerdict, DashboardStatus, Mergeability, PullRequestAddress, ReviewVerdict,
};
use gh_models::time::relative_age;
use gh_settings::{Category, Settings, SettingsChange};
use gpui::{
    App, Context, Div, FocusHandle, ListAlignment, ListSizingBehavior, ListState, Window, div,
    list, prelude::*, px,
};
use menus::MenuKind;
use pull_request::pull_request;
use std::{cmp::Ordering, collections::BTreeSet};

gpui::actions!(gh_frontend, [Dismiss]);

/// Borrowed dashboard inputs from the host's current presentation state.
pub struct Data<'a> {
    pub dashboard: &'a DashboardState,
    pub settings: &'a Settings,
    pub backend: &'a BackendStatus,
    pub cli_failure: Option<GitHubCliFailure>,
    pub graphql_remaining: Option<u32>,
}

pub enum Action {
    ChangeSettings(SettingsChange),
    Refresh,
    OpenSettings,
    OpenUpdate,
    Quit,
    OpenPullRequest(PullRequestAddress),
    OpenChecks(PullRequestAddress),
    OpenReviewComments(PullRequestAddress),
}

/// Connects dashboard controls to the host without giving the view transport or native handles.
pub trait Host: Clone + 'static {
    fn with_data<T>(&self, render: impl FnOnce(Data<'_>) -> T) -> T;
    fn act(&self, action: Action, cx: &mut App);
    fn reconnect(&self, cx: &mut App);
    fn has_glass() -> bool;
    fn glass_layout(bounds: Option<gpui::Bounds<gpui::Pixels>>, filtered: bool, warning: bool);
    fn glass_outline(index: u8, color: gpui::Rgba);
    fn category_glass(bounds: Option<gpui::Bounds<gpui::Pixels>>, selection: &str);
    fn category_glass_outline(color: gpui::Rgba);
    fn palette(window: &Window) -> Palette;
    fn compare_names(left: &str, right: &str) -> Ordering;
    fn failure(error: &BackendFailure) -> String;
    fn now_ms() -> i64;
    fn has_update(cx: &App) -> bool;
    fn resize(&self, height: f32, window: &mut Window, cx: &mut App);
    fn dismiss(&self, cx: &mut App);
    fn menu_port() -> &'static dyn MenuPort;
    /// A normal window: the dashboard takes the size of the window, and does
    /// not ask for the size of its content.
    fn fills_window() -> bool {
        false
    }
    /// What the app puts around the dashboard. Most systems add nothing.
    fn frame(content: gpui::AnyElement, _window: &mut Window) -> gpui::AnyElement {
        content
    }
}

/// The width of the menu bar panel.
pub const WIDTH: f32 = 440.;

pub struct Dashboard<H> {
    host: H,
    focus: FocusHandle,
    menu: Option<(MenuKind, u64)>,
    menu_sequence: u64,
    collapsed: BTreeSet<String>,
    list: ListState,
    item_keys: Vec<String>,
    warning_hovered: bool,
    warning_open: bool,
}

impl<H: Host> Dashboard<H> {
    pub fn new(focus: FocusHandle, host: H) -> Self {
        Self {
            host,
            focus,
            menu: None,
            menu_sequence: 0,
            collapsed: BTreeSet::new(),
            list: ListState::new(0, ListAlignment::Top, px(100.)),
            item_keys: Vec::new(),
            warning_hovered: false,
            warning_open: false,
        }
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.warning_hovered = false;
        self.warning_open = false;
        cx.notify();
    }

    pub fn reset_focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    fn listing(&mut self, data: &Data<'_>, p: Palette, width: f32, cx: &Context<Self>) -> Div {
        let sections = data
            .dashboard
            .visible_sections_with(data.settings, H::compare_names);
        let empty = sections.is_empty();
        let warning = match data.dashboard.status() {
            DashboardStatus::Failed(error) if data.dashboard.has_snapshot() => Some(format!(
                "Showing last successful results. {}",
                H::failure(error)
            )),
            DashboardStatus::Failed(error) => Some(H::failure(error)),
            _ => None,
        };
        let unwatched =
            data.settings.category == Category::AllOpen && data.settings.repositories.is_empty();
        column()
            .when(H::fills_window(), |body| body.flex_1())
            .min_h_0()
            .px(px(12.))
            .py(px(12.))
            .when_some(warning, |body, message| {
                body.child(
                    column()
                        .w_full()
                        .flex_none()
                        .child(
                            live_alert(
                                "dashboard-refresh-status",
                                message.clone(),
                                label(message, 12.5, p.warning)
                                    .w_full()
                                    .whitespace_normal(),
                            )
                            .w_full(),
                        )
                        .child(row().justify_end().child(control(
                            "retry-dashboard",
                            "Retry",
                            p,
                            {
                                let host = self.host.clone();
                                move |cx| host.act(Action::Refresh, cx)
                            },
                        ))),
                )
            })
            .when_some(
                auth_panel(
                    data.backend,
                    data.cli_failure,
                    p,
                    {
                        let host = self.host.clone();
                        move |cx| host.reconnect(cx)
                    },
                    H::failure,
                ),
                |body, panel| body.child(panel),
            )
            .when(empty && data.dashboard.has_snapshot(), |body| {
                body.child(label(
                    if unwatched {
                        "Add repositories in Settings > Notifications to list their open pull requests."
                    } else if data.settings.focus.is_some() {
                        "No pull requests in this repository."
                    } else {
                        "No pull requests in this category."
                    },
                    12.5,
                    p.secondary,
                ))
            })
            .when(empty && unwatched, |body| {
                let host = self.host.clone();
                body.child(row().child(control("add-repositories", "Open Settings", p, move |cx| {
                    host.act(Action::OpenSettings, cx)
                })))
            })
            .when_some(self.repository_list(sections, data, p, width, cx), |body, list| {
                body.child(list)
            })
    }

    fn repository_list(
        &mut self,
        sections: Vec<gh_models::dashboard::RepositorySection<'_>>,
        data: &Data<'_>,
        p: Palette,
        width: f32,
        cx: &Context<Self>,
    ) -> Option<gpui::List> {
        enum Item {
            Repository {
                id: String,
                name: String,
                count: usize,
                collapsed: bool,
            },
            PullRequest {
                row: gh_models::dashboard::DashboardRow,
                first: bool,
                last: bool,
            },
        }
        let mut items = Vec::new();
        let mut keys = Vec::new();
        for section in sections {
            let id = section.repository.id();
            let collapsed = self.collapsed.contains(&id);
            let count = section.rows.len();
            keys.push(id.clone());
            items.push(Item::Repository {
                id: id.clone(),
                name: section.repository.full_name(),
                count,
                collapsed,
            });
            if !collapsed {
                for (index, row) in section.rows.into_iter().enumerate() {
                    keys.push(format!("{id}#{}", row.address.number));
                    items.push(Item::PullRequest {
                        row: row.clone(),
                        first: index == 0,
                        last: index + 1 == count,
                    });
                }
            }
        }
        if keys != self.item_keys {
            let mut offset = self.list.logical_scroll_top();
            let retained = self
                .item_keys
                .get(offset.item_ix)
                .and_then(|key| keys.iter().position(|candidate| candidate == key));
            self.list.reset(items.len());
            if let Some(index) = retained {
                offset.item_ix = index;
                self.list.scroll_to(offset);
            }
            self.item_keys = keys;
        }
        if items.is_empty() {
            return None;
        }
        let host = self.host.clone();
        let view = cx.entity().downgrade();
        let max_height = if data.settings.focus.is_some() {
            470.
        } else {
            505.
        };
        Some(
            list(self.list.clone(), move |index, _, _| match &items[index] {
                Item::Repository {
                    id,
                    name,
                    count,
                    collapsed,
                } => {
                    let repo = id.clone();
                    let view = view.clone();
                    let transparent = p.card.opacity(0.);
                    column()
                        .gap_0()
                        .id(id.clone())
                        .pt_2()
                        // Keep the header and its focus ring clear of the first card.
                        .when(!collapsed, |section| section.pb_2())
                        .child(
                            control("section-name", "", p, move |cx| {
                                view.update(cx, |dashboard, cx| {
                                    if !dashboard.collapsed.remove(&repo) {
                                        dashboard.collapsed.insert(repo.clone());
                                    }
                                    cx.notify();
                                })
                                .ok();
                            })
                            .aria_label(format!("{name}, {count} pull requests"))
                            .aria_expanded(!collapsed)
                            .justify_start()
                            // The chevron starts at the leading edge of the cards below.
                            .pl_0()
                            .border_color(transparent)
                            .child(icon(
                                if *collapsed {
                                    "chevron.right"
                                } else {
                                    "chevron.down"
                                },
                                p.secondary,
                            ))
                            .child(
                                label(name.clone(), 12.5, p.foreground)
                                    .ml(px(6.))
                                    .truncate(),
                            )
                            .child(chip(&count.to_string(), p.secondary).ml_2()),
                        )
                        .into_any_element()
                }
                Item::PullRequest { row, first, last } => div()
                    .id(format!(
                        "{}#{}",
                        row.address.repository.id(),
                        row.address.number
                    ))
                    // The list measures its height without a width, so wrapped lines need one.
                    .w(px(width - 24.))
                    .child(pull_request(host.clone(), row, *first, *last, p))
                    .into_any_element(),
            })
            .with_sizing_behavior(if H::fills_window() {
                ListSizingBehavior::Auto
            } else {
                ListSizingBehavior::Infer
            })
            .w_full()
            .min_h_0()
            .map(|list| {
                if H::fills_window() {
                    list.flex_1()
                } else {
                    list.max_h(px(max_height))
                }
            }),
        )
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
        let open = match data.dashboard.category_count() {
            Some(total) if data.settings.focus.is_some() => {
                format!("{} of {total} shown", rows.len())
            }
            _ => format!("{} open", rows.len()),
        };
        let count = format!("{open}   ·   {failing} failing   ·   {ready} ready");
        let summary = match data.dashboard.refreshed_at_ms() {
            Some(time) => format!("Updated {}   ·   {count}", relative_age(H::now_ms(), time)),
            None => count,
        };
        row()
            .h(px(39.))
            .px(px(14.))
            .border_t_1()
            .border_color(p.border)
            .child(label(summary, 11.5, p.secondary).flex_1().truncate())
            .when_some(data.graphql_remaining, |footer, remaining| {
                footer.child(label(format!("{remaining} calls left"), 11.5, p.secondary))
            })
    }
}
