use crate::{Dismiss, Shell, backend, dispatch, platform, resize_dashboard, ui::*};
use gh_rust_frontend::{
    dashboard::{
        CheckState, CheckVerdict, DashboardRow, DashboardStatus, Mergeability, ReviewVerdict,
    },
    frontend::{BackendStatus, Event},
    settings::{Category, PullRequestSort, RepositorySort, SettingsChange},
};
use gpui::{App, Context, Div, FocusHandle, FontWeight, Role, Window, div, prelude::*, px};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Category,
    Repositories,
    Sort,
    More,
}

pub struct Dashboard {
    focus: FocusHandle,
    menu: Option<Menu>,
    collapsed: BTreeSet<String>,
}

impl Dashboard {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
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

    fn header(&self, p: Palette, cx: &Context<Self>) -> Div {
        let shell = cx.global::<Shell>();
        let category = match shell.frontend.settings().category {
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
        let count = shell.frontend.visible_rows().len();
        let category_label = if shell.frontend.has_snapshot() {
            format!("{category}   {count}")
        } else {
            category.to_owned()
        };
        let focus = shell.frontend.settings().focus.clone();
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
                        .child(control("clear-filter", "Clear", p, |cx| {
                            dispatch(Event::ChangeSettings(SettingsChange::Focus(None)), cx)
                        })),
                )
            })
            .when_some(self.menu, |header, menu| {
                header.child(self.menu(menu, p, cx))
            })
    }

    fn menu(&self, menu: Menu, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        let frontend = &cx.global::<Shell>().frontend;
        let settings = frontend.settings();
        let view = cx.entity().downgrade();
        let choice = move |id: String, title: String, is_selected, change: SettingsChange| {
            let view = view.clone();
            toggled(
                control(id, title, p, move |cx| {
                    view.update(cx, |dashboard, cx| dashboard.close_menu(cx))
                        .ok();
                    dispatch(Event::ChangeSettings(change.clone()), cx);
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
                .children(frontend.available_repositories().into_iter().map(|repo| {
                    choice(
                        repo.id(),
                        repo.full_name(),
                        settings.focus.as_ref() == Some(&repo.id()),
                        SettingsChange::Focus(Some(repo)),
                    )
                })),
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
                    control("refresh", "Refresh", p, move |cx| {
                        view.update(cx, |dashboard, cx| dashboard.close_menu(cx))
                            .ok();
                        retry(cx);
                    })
                })
                .when(crate::updater::has_update(cx), |menu| {
                    menu.child(control(
                        "update",
                        "Update…",
                        p,
                        crate::updater::open_settings,
                    ))
                })
                .child(control("settings", "Settings…", p, |cx| {
                    dispatch(Event::OpenSettings, cx)
                }))
                .child(control("quit", "Quit GHOrchestrator", p, |cx| cx.quit())),
        }
    }

    fn listing(&self, p: Palette, cx: &Context<Self>) -> Div {
        let shell = cx.global::<Shell>();
        let frontend = &shell.frontend;
        let sections = frontend.visible_sections_with(platform::compare_names);
        let empty = sections.is_empty();
        let warning = match frontend.dashboard_status() {
            DashboardStatus::Loading => Some(("Refreshing pull requests…".into(), p.secondary)),
            DashboardStatus::Failed(error) => {
                let text = if frontend.has_snapshot() {
                    format!("Showing last successful results. {}", failure(error))
                } else {
                    failure(error)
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
                    matches!(frontend.dashboard_status(), DashboardStatus::Failed(_)),
                    |row| row.child(control("retry-dashboard", "Retry", p, retry)),
                ))
            })
            .when_some(auth_panel(shell, p, false), |body, panel| body.child(panel))
            .when(empty && frontend.has_snapshot(), |body| {
                body.child(label(
                    if frontend.settings().focus.is_some() {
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
                let expanded = frontend.expanded_checks();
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
                            pull_request(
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

    fn footer(&self, p: Palette, cx: &Context<Self>) -> Div {
        let shell = cx.global::<Shell>();
        let frontend = &shell.frontend;
        let rows = frontend.visible_rows();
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
        let quota = shell
            .diagnostics
            .iter()
            .rev()
            .filter_map(|record| record.rate_limit.as_ref())
            .find(|quota| quota.resource == "graphql");
        row()
            .h(px(39.))
            .px(px(14.))
            .border_t_1()
            .border_color(p.border)
            .child(label(count, 11.5, p.secondary).flex_1())
            .when_some(quota, |footer, quota| {
                footer.child(label(
                    format!("{} points left", quota.remaining),
                    11.5,
                    p.secondary,
                ))
            })
    }
}

impl gpui::Render for Dashboard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current();
        let background = if p.solid {
            p.background
        } else {
            p.background.opacity(0.96)
        };
        let content = column()
            .gap_0()
            .flex_none()
            .child(self.header(p, cx))
            .child(div().h(px(1.)).bg(p.border))
            .child(self.listing(p, cx))
            .when(cx.global::<Shell>().frontend.has_snapshot(), |content| {
                content.child(self.footer(p, cx))
            });
        root(
            column()
                .gap_0()
                .size_full()
                .rounded(px(12.))
                .bg(background)
                .text_color(p.foreground)
                .text_size(px(12.5))
                .child(content)
                .on_children_prepainted(|bounds, window, _| {
                    if let Some(bounds) = bounds.first() {
                        let height: f32 = bounds.size.height.into();
                        window
                            .on_next_frame(move |window, cx| resize_dashboard(height, window, cx));
                    }
                }),
            &self.focus,
            cx,
        )
        .overflow_y_scroll()
        .on_action(cx.listener(|_, _: &Dismiss, _, cx| {
            cx.defer(|cx| crate::dismiss_dashboard(true, cx));
        }))
    }
}

fn retry(cx: &mut App) {
    if matches!(
        cx.global::<Shell>().frontend.backend_status(),
        BackendStatus::Failed(_)
    ) {
        backend::start(cx);
    } else {
        dispatch(Event::Refresh, cx);
    }
}

pub fn auth_panel(shell: &Shell, p: Palette, settings: bool) -> Option<Div> {
    let section = column();
    Some(match shell.frontend.backend_status() {
        BackendStatus::Starting => section.child(label(
            "Connecting to the GitHub service…",
            12.5,
            p.secondary,
        )),
        BackendStatus::NotConfigured => section
            .child(
                label("GitHub sign-in is unavailable", 13., p.foreground)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(label(
                "This build has no GitHub OAuth client configured.",
                12.5,
                p.secondary,
            )),
        BackendStatus::SignedOut => section
            .child(label(
                "Sign in to GitHub to see your pull requests.",
                12.5,
                p.secondary,
            ))
            .child(row().child(control(
                "sign-in",
                "Sign in with GitHub",
                p,
                backend::sign_in,
            ))),
        BackendStatus::Authorizing {
            user_code,
            verification_url,
        } => {
            let code = user_code.clone();
            let url = verification_url.clone();
            section
                .child(label(
                    if code.is_empty() {
                        "Requesting a device code…"
                    } else {
                        "Enter this code on GitHub."
                    },
                    12.5,
                    p.secondary,
                ))
                .when(!code.is_empty(), |section| {
                    section
                        .child(
                            label(code.clone(), 20., p.foreground)
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(
                            row()
                                .child(control("copy-code", "Copy code", p, move |_| {
                                    platform::copy(&code)
                                }))
                                .child(control("open-device-page", "Open GitHub", p, move |_| {
                                    platform::open_url(&url)
                                })),
                        )
                })
                .child(row().child(control(
                    "cancel-login",
                    "Cancel",
                    p,
                    backend::cancel_sign_in,
                )))
        }
        BackendStatus::Ready(_) => {
            if !settings {
                return None;
            }
            section
                .child(label(
                    shell.account.as_ref().map_or_else(
                        || "Signed in to GitHub".into(),
                        |name| format!("Signed in as @{name}"),
                    ),
                    13.,
                    p.foreground,
                ))
                .child(row().child(control("sign-out", "Sign out", p, backend::sign_out)))
        }
        BackendStatus::Reconnecting(_) => section.child(label(
            "Reconnecting to the GitHub service…",
            12.5,
            p.warning,
        )),
        BackendStatus::Failed(error) => {
            section.child(label(failure(error), 12.5, p.warning)).child(
                row()
                    .child(control("retry-login", "Reconnect", p, backend::start))
                    .child(control(
                        "sign-in",
                        "Sign in with GitHub",
                        p,
                        backend::sign_in,
                    )),
            )
        }
    })
}

fn pull_request(pr: &DashboardRow, checks: Option<&CheckState>, p: Palette) -> impl IntoElement {
    let title_address = pr.address.clone();
    let check_address = pr.address.clone();
    let review_address = pr.address.clone();
    let (verdict, tint) = verdict(pr.verdict, p);
    let review = match pr.review {
        ReviewVerdict::None => ("No reviews", p.secondary),
        ReviewVerdict::Required => ("Review required", p.warning),
        ReviewVerdict::Approved => ("Approved", p.success),
        ReviewVerdict::ChangesRequested => ("Changes requested", p.danger),
    };
    let conflicts = match pr.mergeability {
        Mergeability::Conflicting => ("Conflicts", p.danger),
        Mergeability::Mergeable => ("No conflicts", p.success),
        Mergeability::Unknown => ("Checking conflicts", p.secondary),
    };
    let mut metadata = format!("#{}", pr.address.number);
    if let Some(author) = &pr.author {
        metadata.push_str(&format!("   ·   by @{author}"));
    }
    if let Some(updated) = pr.updated_at_ms {
        let minutes = (now_ms().saturating_sub(updated) / 60_000).max(0);
        metadata.push_str(&format!("   ·   Updated {minutes} min ago"));
    }
    card(p)
        .id(format!("pr-{}", pr.address.number))
        .child(
            control("title", pr.title.clone(), p, move |cx| {
                dispatch(Event::OpenPullRequest(title_address.clone()), cx)
            })
            .role(Role::Link)
            .justify_start()
            .border_color(p.card)
            .text_color(p.accent)
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .px_0(),
        )
        .child(label(metadata, 11.5, p.secondary))
        .child(
            row()
                .child(chip(
                    if pr.is_draft { "Draft" } else { "Open" },
                    p.secondary,
                ))
                .child(chip(review.0, review.1))
                .child(chip(conflicts.0, conflicts.1)),
        )
        .child(
            row()
                .child(toggled(
                    control("checks", verdict, p, move |cx| {
                        dispatch(Event::ToggleChecks(check_address.clone()), cx)
                    })
                    .flex_1()
                    .justify_start()
                    .text_color(tint),
                    checks.is_some(),
                    Role::Button,
                ))
                .child(
                    control("review-comments", "Review comments", p, move |cx| {
                        dispatch(
                            Event::OpenReviewComments {
                                address: review_address.clone(),
                                thread_url: None,
                            },
                            cx,
                        )
                    })
                    .aria_label(format!("Review comments on {}", pr.title))
                    .role(Role::Link),
                ),
        )
        .when_some(checks, |card, checks| card.child(check_details(checks, p)))
}

fn check_details(checks: &CheckState, p: Palette) -> Div {
    match checks {
        CheckState::Ready(details) => column()
            .when(details.entries.is_empty(), |body| {
                body.child(label("No check details are available.", 12.5, p.secondary))
            })
            .children(details.entries.iter().enumerate().map(|(index, check)| {
                let (status, color) = verdict(check.verdict, p);
                let name = check.name.clone();
                row()
                    .py_1()
                    .child(
                        column()
                            .gap_0()
                            .flex_1()
                            .child(
                                label(name.clone(), 12.5, p.foreground)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(label(status, 11.5, color))
                            .when_some(check.context.clone(), |col, context| {
                                col.child(label(context, 11.5, p.secondary))
                            }),
                    )
                    .when_some(check.url.clone(), |row, url| {
                        row.child(
                            control(("check-link", index), "Open on GitHub", p, move |cx| {
                                dispatch(Event::OpenGitHub(url.clone()), cx)
                            })
                            .aria_label(format!("Open {name} on GitHub"))
                            .role(Role::Link),
                        )
                    })
            })),
        CheckState::Loading => label("Loading check details…", 12.5, p.secondary),
        CheckState::Failed(error) => label(failure(error), 12.5, p.warning),
        _ => label(
            "Check details are unavailable. Refresh to try again.",
            12.5,
            p.secondary,
        ),
    }
}
