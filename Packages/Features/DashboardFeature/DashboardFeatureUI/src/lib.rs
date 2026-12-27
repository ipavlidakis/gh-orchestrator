#![forbid(unsafe_code)]

mod menus;
mod pull_request;
mod render;

use account_feature_core::{BackendStatus, GitHubCliFailure};
use account_feature_ui::auth_panel;
use dashboard_feature_core::DashboardState;
use gh_design_system::*;
use gh_models::dashboard::{
    BackendFailure, CheckState, CheckVerdict, DashboardStatus, Mergeability, PullRequestAddress,
    ReviewVerdict,
};
use gh_models::time::relative_age;
use gh_settings::{Category, Settings, SettingsChange};
use gpui::{
    App, Context, Div, FocusHandle, ListAlignment, ListSizingBehavior, ListState, Role, Window,
    div, list, prelude::*, px,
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
    pub expanded_checks: Option<(&'a PullRequestAddress, &'a CheckState)>,
    pub graphql_remaining: Option<u32>,
}

pub enum Action {
    ChangeSettings(SettingsChange),
    Refresh,
    OpenSettings,
    OpenUpdate,
    Quit,
    OpenPullRequest(PullRequestAddress),
    ToggleChecks(PullRequestAddress),
    OpenReviewComments(PullRequestAddress),
    OpenGitHub(String),
}

/// Connects dashboard controls to the host without giving the view transport or native handles.
pub trait Host: Clone + 'static {
    fn with_data<T>(&self, render: impl FnOnce(Data<'_>) -> T) -> T;
    fn act(&self, action: Action, cx: &mut App);
    fn reconnect(&self, cx: &mut App);
    fn has_glass() -> bool;
    fn glass_layout(bounds: Option<gpui::Bounds<gpui::Pixels>>, filtered: bool);
    fn glass_outline(index: u8, color: gpui::Rgba);
    fn palette(window: &Window) -> Palette;
    fn compare_names(left: &str, right: &str) -> Ordering;
    fn failure(error: &BackendFailure) -> String;
    fn now_ms() -> i64;
    fn has_update(cx: &App) -> bool;
    fn resize(&self, height: f32, window: &mut Window, cx: &mut App);
    fn dismiss(&self, cx: &mut App);
    fn menu_port() -> &'static dyn MenuPort;
}

pub struct Dashboard<H> {
    host: H,
    focus: FocusHandle,
    menu: Option<(MenuKind, u64)>,
    menu_sequence: u64,
    collapsed: BTreeSet<String>,
    list: ListState,
    item_keys: Vec<String>,
    open_index: Option<usize>,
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
            open_index: None,
        }
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    pub fn reset_focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    fn header(&self, data: &Data<'_>, p: Palette, cx: &Context<Self>) -> Div {
        let host = self.host.clone();
        let category = match data.settings.category {
            Category::Authored => "Authored by me",
            Category::ReviewRequested => "Needs my review",
        };
        let selection = match data.dashboard.category_count() {
            Some(total) if data.settings.focus.is_some() => {
                let shown = data.dashboard.filtered_rows(data.settings).count();
                format!("{category}   {shown}/{total}")
            }
            Some(total) => format!("{category}   {total}"),
            None => category.to_owned(),
        };
        let tracked = self.menu.map(|(kind, _)| kind);
        let focus = data.settings.focus.clone();
        let mut filter_palette = p;
        filter_palette.foreground = if focus.is_some() {
            p.accent
        } else {
            p.foreground
        };
        column()
            .w_full()
            .px(px(14.))
            .pt(px(14.))
            .pb(px(10.))
            .child(
                row()
                    .child(mark())
                    .child(self.menu_trigger(MenuKind::Category, cx, |open| {
                        pop_up_button(
                            "category",
                            "Category",
                            selection,
                            tracked == Some(MenuKind::Category),
                            true,
                            p,
                            move |window, cx| open(window, cx),
                        )
                    }))
                    .child(div().flex_1())
                    .child(self.header_actions(filter_palette, p, focus.is_some(), cx)),
            )
            .when_some(focus, |header, focus| {
                header.child(
                    row()
                        .child(icon("line.3.horizontal.decrease", p.accent))
                        .child(
                            label(format!("Filtered to {focus}"), 11.5, p.secondary)
                                .flex_1()
                                .truncate(),
                        )
                        .child(button(
                            "clear-filter",
                            "Clear",
                            ButtonStyle::Small,
                            true,
                            p,
                            move |_, cx| {
                                let host = host.clone();
                                cx.defer(move |cx| {
                                    host.act(
                                        Action::ChangeSettings(SettingsChange::Focus(None)),
                                        cx,
                                    )
                                });
                            },
                        )),
                )
            })
    }

    fn header_actions(
        &self,
        filter_palette: Palette,
        p: Palette,
        filtered: bool,
        cx: &Context<Self>,
    ) -> Div {
        let glass = !p.solid && H::has_glass();
        if !glass {
            H::glass_layout(None, false);
        }
        let actions = [
            (
                MenuKind::Repositories,
                "filter",
                "Filter repositories",
                "line.3.horizontal.decrease",
                filter_palette,
            ),
            (MenuKind::Sort, "sort", "Sort", "arrow.up.arrow.down", p),
            (MenuKind::More, "more", "More", "ellipsis", p),
        ];
        row()
            .relative()
            .children(actions.into_iter().enumerate().map(
                |(index, (menu, id, label, symbol, palette))| {
                    self.menu_trigger(menu, cx, move |open| {
                        let outline = glass.then(|| {
                            Box::new(move |color| H::glass_outline(index as u8, color))
                                as Box<dyn Fn(gpui::Rgba)>
                        });
                        toolbar_icon_button(
                            id,
                            label,
                            symbol,
                            IconButtonKind::Push,
                            outline,
                            palette,
                            move |window, cx| open(window, cx),
                        )
                    })
                },
            ))
            .when(glass, |group| {
                group.child(
                    gpui::canvas(
                        move |bounds, _, _| H::glass_layout(Some(bounds), filtered),
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            })
    }

    fn listing(&mut self, data: &Data<'_>, p: Palette, cx: &Context<Self>) -> Div {
        let sections = data
            .dashboard
            .visible_sections_with(data.settings, H::compare_names);
        let empty = sections.is_empty();
        let failed = matches!(data.dashboard.status(), DashboardStatus::Failed(_));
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
            .min_h_0()
            .px(px(12.))
            .py(px(12.))
            .when_some(warning, |body, (message, color)| {
                body.child(
                    column()
                        .w_full()
                        .flex_none()
                        .child(
                            label(message.clone(), 12.5, color)
                                .w_full()
                                .whitespace_normal()
                                .id("dashboard-refresh-status")
                                .role(if failed { Role::Alert } else { Role::Status })
                                .aria_label(message),
                        )
                        .when(failed, |warning| {
                            warning.child(row().justify_end().child(control(
                                "retry-dashboard",
                                "Retry",
                                p,
                                {
                                    let host = self.host.clone();
                                    move |cx| host.act(Action::Refresh, cx)
                                },
                            )))
                        }),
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
                    if data.settings.focus.is_some() {
                        "No pull requests in this repository."
                    } else {
                        "No pull requests in this category."
                    },
                    12.5,
                    p.secondary,
                ))
            })
            .when_some(self.repository_list(sections, data, p, cx), |body, list| {
                body.child(list)
            })
    }

    fn repository_list(
        &mut self,
        sections: Vec<gh_models::dashboard::RepositorySection<'_>>,
        data: &Data<'_>,
        p: Palette,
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
        let mut open_index = None;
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
                    if data
                        .expanded_checks
                        .is_some_and(|(address, _)| address == &row.address)
                    {
                        open_index = Some(items.len());
                    }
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
        for index in [self.open_index, open_index].into_iter().flatten() {
            if index < items.len() {
                self.list.remeasure_items(index..index + 1);
            }
        }
        self.open_index = open_index;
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
                            .gap_2()
                            .border_color(transparent)
                            .child(icon(
                                if *collapsed {
                                    "chevron.right"
                                } else {
                                    "chevron.down"
                                },
                                p.secondary,
                            ))
                            .child(label(name.clone(), 12.5, p.foreground).flex_1().truncate())
                            .child(chip(&count.to_string(), p.secondary)),
                        )
                        .into_any_element()
                }
                Item::PullRequest { row, first, last } => host.with_data(|data| {
                    let checks = data
                        .expanded_checks
                        .filter(|(address, _)| *address == &row.address)
                        .map(|(_, checks)| checks);
                    div()
                        .id(format!(
                            "{}#{}",
                            row.address.repository.id(),
                            row.address.number
                        ))
                        .child(pull_request(host.clone(), row, checks, *first, *last, p))
                        .into_any_element()
                }),
            })
            .with_sizing_behavior(ListSizingBehavior::Infer)
            .w_full()
            .min_h_0()
            .max_h(px(max_height)),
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
