#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

use gh_backend::dashboard::Diagnostic;
use gh_design_system::*;
use gh_settings::{OpenDestination, QueryLimit, Settings, SettingsChange};
use gpui::{App, Div, NativeView, ScrollHandle, Stateful, prelude::*, px};
use settings_feature_core::Pane;

pub fn page(
    pane: Pane,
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
        .pt(px(if matches!(pane, Pane::General | Pane::Account) {
            6.
        } else {
            24.
        }))
        .pb(px(24.))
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

pub fn layout(pane: Pane, details: Stateful<Div>, p: Palette, sidebar: Option<NativeView>) -> Div {
    row()
        .size_full()
        .gap_0()
        .text_color(p.foreground)
        .text_size(px(typography::BODY))
        .child(
            Sidebar::surface(p, 212.)
                .h_full()
                .border_r_1()
                .border_color(p.separator)
                .child(WindowChrome::row().child(WindowChrome::traffic_light_lane()))
                .children(sidebar.map(|view| gpui::div().flex_1().min_h_0().w_full().child(view))),
        )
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

pub fn general(
    settings: &Settings,
    p: Palette,
    apply: impl Fn(SettingsChange, &mut App) + Clone + 'static,
) -> Div {
    let destinations = [OpenDestination::Browser, OpenDestination::InApp];
    let segments = ["Browser", "In App"].map(|title| Segment {
        title: title.into(),
        count: None,
    });
    let poll = i64::from(settings.polling_seconds);
    let show_dock = apply.clone();
    let start_at_login = apply.clone();
    let open_destination = apply.clone();
    form_group(
        "Application",
        [
            form_row(
                "Show Dock icon",
                Some("Off keeps GHOrchestrator in the menu bar only.".into()),
                toggle_switch(
                    "dock",
                    "Show Dock icon",
                    !settings.hide_dock_icon,
                    true,
                    p,
                    move |show, cx| show_dock(SettingsChange::HideDockIcon(!show), cx),
                ),
                p,
            ),
            form_row(
                "Start at login",
                None,
                toggle_switch(
                    "login",
                    "Start at login",
                    settings.start_at_login,
                    true,
                    p,
                    move |on, cx| start_at_login(SettingsChange::StartAtLogin(on), cx),
                ),
                p,
            ),
            form_row(
                "Open pull requests",
                Some("Choose where dashboard pull requests open.".into()),
                segmented_control(
                    "open-destination",
                    "Open pull requests",
                    &segments,
                    SegmentSelection {
                        index: usize::from(settings.open_destination == OpenDestination::InApp),
                        enabled: true,
                    },
                    SegmentSize::Regular,
                    p,
                    move |index, cx| {
                        open_destination(SettingsChange::OpenDestination(destinations[index]), cx)
                    },
                ),
                p,
            ),
            form_row(
                "Refresh interval",
                Some("The dashboard refreshes even when it is closed.".into()),
                row()
                    .gap_2()
                    .child(
                        label(poll.to_string(), typography::BODY, p.foreground)
                            .w(px(48.))
                            .h(px(24.))
                            .px_2()
                            .flex()
                            .items_center()
                            .justify_end()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.content),
                    )
                    .child(stepper_arrows(
                        "poll-interval",
                        "Refresh interval",
                        poll < 900,
                        poll > 15,
                        p,
                        move |step, cx| {
                            let value = match step {
                                Step::Increase => (poll + 15).min(900),
                                Step::Decrease => (poll - 15).max(15),
                            };
                            apply(SettingsChange::PollingSeconds(value), cx);
                        },
                    ))
                    .child(label("seconds", typography::CAPTION, p.secondary)),
                p,
            ),
        ],
        None,
        p,
    )
}

pub fn diagnostics(
    settings: &Settings,
    history: &[Diagnostic],
    p: Palette,
    apply: impl Fn(SettingsChange, &mut App) + Clone + 'static,
    export: impl Fn(&mut App) + Clone + 'static,
    report: impl Fn(&mut App) + Clone + 'static,
    export_failed: bool,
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
        .child(form_group(
            "Query limits",
            limit_values.into_iter().map(|(label, limit, value, max)| {
                let apply = apply.clone();
                let value = i64::from(value);
                let number = label;
                form_row(
                    number,
                    None,
                    row()
                        .gap_2()
                        .child(
                            gh_design_system::label(
                                value.to_string(),
                                typography::BODY,
                                p.foreground,
                            )
                            .w(px(48.))
                            .h(px(24.))
                            .px_2()
                            .flex()
                            .items_center()
                            .justify_end()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.content),
                        )
                        .child(stepper_arrows(
                            number,
                            number,
                            value < max,
                            value > 1,
                            p,
                            move |step, cx| {
                                let next = match step {
                                    Step::Increase => (value + 1).min(max),
                                    Step::Decrease => (value - 1).max(1),
                                };
                                apply(SettingsChange::QueryLimit(limit, next), cx);
                            },
                        )),
                    p,
                )
            }),
            None,
            p,
        ))
        .child(form_group(
            "Support",
            [
                form_row(
                    "Diagnostics report",
                    Some("Save a text file with recent request outcomes. Review it before attaching it on GitHub.".into()),
                    control("export-diagnostics", "Save Diagnostics…", p, export),
                    p,
                ),
                form_row(
                    "Report a bug",
                    Some("Open a new issue draft on GitHub and attach the report if you choose.".into()),
                    control("report-bug", "Open GitHub…", p, report),
                    p,
                ),
            ],
            export_failed.then_some("Could not save diagnostics. Choose a writable location and try again.".into()),
            p,
        ))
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
                .when(!history.is_empty(), |group| {
                    group.child(table(
                        "github-request-history",
                        ["Method", "Request", "Status", "Calls left"].map(Into::into),
                        history.iter().rev().map(|record| {
                            let request = record.operation.as_ref().unwrap_or(&record.endpoint);
                            let mut status = record
                                .status
                                .map_or_else(|| "No HTTP response".into(), |code| code.to_string());
                            if let Some(error) = &record.error_message {
                                status.push_str(": ");
                                status.push_str(error);
                            }
                            let remaining = record.rate_limit.as_ref().map_or_else(
                                || "—".into(),
                                |quota| format!("{} · {}", quota.remaining, quota.resource),
                            );
                            [record.method.clone(), request.clone(), status, remaining]
                                .map(Into::into)
                        }),
                        p,
                    ))
                }),
        )
}
