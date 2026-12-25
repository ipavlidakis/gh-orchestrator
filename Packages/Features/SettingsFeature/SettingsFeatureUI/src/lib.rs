#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

use gh_backend::dashboard::Diagnostic;
use gh_design_system::*;
use gh_settings::{OpenDestination, QueryLimit, Settings, SettingsChange};
use gpui::{App, Div, FontWeight, Role, ScrollHandle, Stateful, prelude::*, px};
use settings_feature_core::Pane;

pub fn page(
    p: Palette,
    read_error: Option<&str>,
    save_error: Option<&str>,
    scroll: Option<&ScrollHandle>,
    retry_save: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    column()
        .id("settings-page")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .when_some(scroll, |page, scroll| page.track_scroll(scroll))
        .px(px(spacing::CONTENT_INSET))
        .py(px(24.))
        .gap(px(spacing::CONTENT_GAP))
        .when_some(read_error, |page, error| {
            page.child(label(error.to_owned(), typography::BODY, p.warning))
        })
        .when_some(
            save_error.filter(|_| read_error.is_none()),
            |page, error| {
                page.child(
                    row()
                        .child(label(error.to_owned(), typography::BODY, p.warning))
                        .child(control("retry-save", "Retry save", p, retry_save)),
                )
            },
        )
}

pub fn layout(
    pane: Pane,
    details: Stateful<Div>,
    p: Palette,
    select: impl Fn(Pane, &mut App) + Clone + 'static,
) -> Div {
    row()
        .size_full()
        .gap_0()
        .text_color(p.foreground)
        .text_size(px(typography::BODY))
        .child(sidebar(pane, p, select))
        .child(
            column()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap_0()
                .bg(p.content)
                .child(WindowChrome::row().px(px(spacing::CONTENT_INSET)).child(
                    WindowChrome::title(pane.title(), p).text_size(px(typography::PAGE_TITLE)),
                ))
                .child(details),
        )
}

fn sidebar(selected: Pane, p: Palette, select: impl Fn(Pane, &mut App) + Clone + 'static) -> Div {
    Sidebar::surface(p, 212.)
        .h_full()
        .border_r_1()
        .border_color(p.separator)
        .child(WindowChrome::row().child(WindowChrome::traffic_light_lane()))
        .child(column().p_3().children(Pane::ALL.into_iter().map(|pane| {
            let name = pane.title();
            let select = select.clone();
            toggled(
                control(name, name, p, move |cx| select(pane, cx))
                    .justify_start()
                    .border_color(p.foreground.opacity(0.0))
                    .when(selected == pane, |item| {
                        item.bg(p.accent.opacity(0.12)).text_color(p.accent)
                    }),
                selected == pane,
                Role::RadioButton,
            )
        })))
}

pub fn general(
    settings: &Settings,
    p: Palette,
    apply: impl Fn(SettingsChange, &mut App) + Clone + 'static,
) -> Div {
    let change = |change: SettingsChange| {
        let apply = apply.clone();
        move |cx: &mut App| apply(change.clone(), cx)
    };
    let show_dock = !settings.hide_dock_icon;
    let start_login = settings.start_at_login;
    let auto_update = settings.automatically_check_for_updates;
    group("Application", p)
        .child(
            setting_row(
                "Show Dock icon",
                "Off keeps GHOrchestrator in the menu bar only.",
                p,
            )
            .child(switch(
                "dock",
                "Show Dock icon",
                show_dock,
                p,
                change(SettingsChange::HideDockIcon(show_dock)),
            )),
        )
        .child(separator(p))
        .child(setting_row("Start at login", "", p).child(switch(
            "login",
            "Start at login",
            start_login,
            p,
            change(SettingsChange::StartAtLogin(!start_login)),
        )))
        .child(separator(p))
        .child(
            setting_row("Automatically check for updates", "", p).child(switch(
                "updates",
                "Automatically check for updates",
                auto_update,
                p,
                change(SettingsChange::AutomaticallyCheckForUpdates(!auto_update)),
            )),
        )
        .child(separator(p))
        .child(
            setting_row(
                "Open pull requests",
                "Choose where dashboard pull requests open.",
                p,
            )
            .child(
                row().children(
                    [
                        (OpenDestination::Browser, "Browser"),
                        (OpenDestination::InApp, "In App"),
                    ]
                    .into_iter()
                    .map(|(destination, label)| {
                        let selected = settings.open_destination == destination;
                        toggled(
                            control(
                                label,
                                label,
                                p,
                                change(SettingsChange::OpenDestination(destination)),
                            )
                            .when(selected, |button| {
                                button.bg(p.accent.opacity(0.12)).text_color(p.accent)
                            }),
                            selected,
                            Role::RadioButton,
                        )
                    }),
                ),
            ),
        )
        .child(separator(p))
        .child(
            setting_row(
                "Refresh interval",
                "The dashboard refreshes even when it is closed.",
                p,
            )
            .child(stepper(
                "poll-interval",
                "Refresh interval",
                i64::from(settings.polling_seconds),
                15,
                900,
                15,
                " s",
                move |value, cx| apply(SettingsChange::PollingSeconds(value), cx),
                p,
            )),
        )
}

pub fn diagnostics(
    settings: &Settings,
    history: &[Diagnostic],
    p: Palette,
    apply: impl Fn(SettingsChange, &mut App) + Clone + 'static,
) -> Div {
    let limits = settings.query_limits;
    let limit_values = [
        ("Search results", QueryLimit::Search, limits.search, 100),
        (
            "Review threads",
            QueryLimit::ReviewThreads,
            limits.review_threads,
            100,
        ),
        (
            "Comments per thread",
            QueryLimit::ReviewComments,
            limits.review_comments,
            20,
        ),
        (
            "Check contexts",
            QueryLimit::CheckContexts,
            limits.check_contexts,
            100,
        ),
    ];
    column()
        .gap(px(20.))
        .child(
            group("Query limits", p).children(limit_values.into_iter().map(
                |(label, limit, value, max)| {
                    let apply = apply.clone();
                    setting_row(label, "", p).child(stepper(
                        label,
                        label,
                        i64::from(value),
                        1,
                        max,
                        1,
                        "",
                        move |value, cx| apply(SettingsChange::QueryLimit(limit, value), cx),
                        p,
                    ))
                },
            )),
        )
        .child(
            group("Request history", p)
                .when(history.is_empty(), |group| {
                    group.child(
                        label(
                            "No GitHub requests recorded in this session.",
                            typography::BODY,
                            p.secondary,
                        )
                        .p_3(),
                    )
                })
                .children(history.iter().rev().map(|record| {
                    let request = record
                        .operation
                        .clone()
                        .unwrap_or_else(|| format!("{} {}", record.method, record.endpoint));
                    let status = record
                        .status
                        .map_or_else(|| "No HTTP response".into(), |code| format!("HTTP {code}"));
                    column()
                        .id(record.id.clone())
                        .p_3()
                        .border_t_1()
                        .border_color(p.border)
                        .child(
                            row()
                                .justify_between()
                                .child(
                                    label(request, typography::BODY, p.foreground)
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(label(status, typography::COMPACT_METADATA, p.secondary)),
                        )
                        .when_some(record.rate_limit.as_ref(), |entry, quota| {
                            entry.child(label(
                                format!("{} · {} remaining", quota.resource, quota.remaining),
                                typography::COMPACT_METADATA,
                                p.secondary,
                            ))
                        })
                        .when_some(record.error_message.clone(), |entry, error| {
                            entry.child(label(error, typography::BODY, p.warning))
                        })
                })),
        )
}
