#![forbid(unsafe_code)]

use gh_backend::dashboard::Diagnostic;
use gh_design_system::*;
use gh_settings::{OpenDestination, QueryLimit, Settings, SettingsChange};
use gpui::{
    AccessibleAction, AnyElement, App, Div, FocusHandle, KeyDownEvent, Role, ScrollHandle,
    Stateful, Window, prelude::*, px, rgb,
};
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
            page.child(live_alert(
                "settings-read-failure",
                error.to_owned(),
                label(error.to_owned(), typography::BODY, p.warning),
            ))
        })
        .when_some(
            save_error.filter(|_| read_error.is_none()),
            |page, error| {
                page.child(
                    row()
                        .child(live_alert(
                            "settings-save-failure",
                            error.to_owned(),
                            label(error.to_owned(), typography::BODY, p.warning),
                        ))
                        .child(control("retry-save", "Retry save", p, retry_save)),
                )
            },
        )
}

/// The pane list of a system that draws no native sidebar.
pub fn sidebar(
    selected: Pane,
    p: Palette,
    // One handle for each pane. The caller retains them.
    focus: &[FocusHandle; 4],
    select: impl Fn(Pane, &mut App) + Clone + 'static,
) -> Stateful<Div> {
    column()
        .id("settings-sidebar")
        .role(Role::TabList)
        .aria_label("Settings")
        .flex_1()
        .min_h_0()
        .gap(px(2.))
        .px(px(8.))
        .children(Pane::ALL.into_iter().enumerate().map(|(index, pane)| {
            let (click, press, access, arrows) = (
                select.clone(),
                select.clone(),
                select.clone(),
                select.clone(),
            );
            let handles = focus.clone();
            let chosen = pane == selected;
            // The symbols of the macOS sidebar.
            let tint = if chosen { rgb(0xffffff) } else { p.accent };
            let symbol = match pane {
                Pane::General => icon("gearshape", tint),
                Pane::Account => icon("person.crop.circle", tint),
                Pane::Notifications => icon("bell", tint),
                Pane::Diagnostics => icon("waveform.path", tint),
            };
            gpui::div()
                .id(pane.title())
                .flex()
                .items_center()
                .gap(px(8.))
                // The sidebar is one Tab stop, at the selected tab.
                .track_focus(&focus[index].clone().tab_stop(pane == selected))
                .role(Role::Tab)
                .aria_label(pane.title())
                .aria_selected(pane == selected)
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .border_1()
                .border_color(gpui::transparent_black())
                .focus(move |style| style.border_color(p.accent))
                .when(chosen, |row| {
                    row.bg(primary_fill()).text_color(rgb(0xffffff))
                })
                .cursor_pointer()
                .child(symbol)
                .child(pane.title())
                .on_click(move |_, _, cx| click(pane, cx))
                .on_action(move |_: &Press, _, cx| {
                    cx.stop_propagation();
                    press(pane, cx);
                })
                .on_a11y_action(AccessibleAction::Click, move |_, _, cx| access(pane, cx))
                // Up and down move the focus and the selection together.
                .on_key_down(move |event: &KeyDownEvent, window: &mut Window, cx| {
                    let next = match event.keystroke.key.as_str() {
                        "up" if index > 0 => index - 1,
                        "down" if index + 1 < Pane::ALL.len() => index + 1,
                        _ => return,
                    };
                    window.focus(&handles[next], cx);
                    cx.stop_propagation();
                    arrows(Pane::ALL[next], cx);
                })
        }))
}

/// The name and version of the app, below the drawn pane list.
pub fn sidebar_footer(version: &str, p: Palette) -> Div {
    row()
        .flex_none()
        .pl(px(18.))
        .pb(px(12.))
        .gap(px(8.))
        .text_size(px(typography::CAPTION))
        .child(
            gpui::div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(20.))
                .rounded(px(5.))
                .bg(primary_fill())
                .child(icon("arrow.triangle.branch", rgb(0xffffff)).points(13)),
        )
        .child(label("GHOrchestrator", typography::CAPTION, p.foreground))
        .child(label(version.to_owned(), typography::CAPTION, p.secondary))
}

pub fn layout(
    pane: Pane,
    details: Stateful<Div>,
    p: Palette,
    sidebar: Option<AnyElement>,
    // The title row of the sidebar holds the macOS window buttons.
    window_buttons: bool,
) -> Div {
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
                .map(|surface| match window_buttons {
                    true => {
                        surface.child(WindowChrome::row().child(WindowChrome::traffic_light_lane()))
                    }
                    // Centres the first tab on the pane title, in the 52 pt title row.
                    false => surface.pt(px(10.)),
                })
                .children(sidebar),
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

/// What the General pane offers on this system.
pub struct General {
    /// The system has a Dock and an in-app pull request window.
    pub mac: bool,
    /// The login item as read back. `None` where it cannot be read.
    pub login: Option<bool>,
    pub login_error: Option<&'static str>,
}

pub fn general(
    settings: &Settings,
    system: General,
    p: Palette,
    apply: impl Fn(SettingsChange, &mut App) + Clone + 'static,
) -> Div {
    let destinations = [OpenDestination::Browser, OpenDestination::InApp];
    let segments = ["Browser", "In App"].map(|title| Segment {
        title: title.into(),
        count: None,
        more: false,
        note: None,
    });
    let poll = i64::from(settings.polling_seconds);
    let show_dock = apply.clone();
    let start_at_login = apply.clone();
    let open_destination = apply.clone();
    let dock = system.mac.then(|| {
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
        )
    });
    let login = form_row(
        "Start at login",
        system.login_error.map(Into::into),
        toggle_switch(
            "login",
            "Start at login",
            system.login.unwrap_or(settings.start_at_login),
            system.login_error != Some(LOGIN_UNREADABLE),
            p,
            move |on, cx| start_at_login(SettingsChange::StartAtLogin(on), cx),
        ),
        p,
    );
    let destination = form_row(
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
    );
    let interval = form_row(
        "Refresh interval",
        Some(if system.mac {
            "The dashboard refreshes even when it is closed.".into()
        } else {
            "How often the open dashboard refreshes.".into()
        }),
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
    );
    form_group(
        "Application",
        dock.into_iter().chain([login, destination, interval]),
        None,
        p,
    )
}

pub const LOGIN_UNREADABLE: &str = "Could not read the login setting of this system.";
pub const LOGIN_FAILED: &str = "Could not change Start at login. Check access and retry.";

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
                        history_rows(history).map(|row| row.map(Into::into)),
                        p,
                    ))
                }),
        )
}

/// One table row for each request. The host lists the newest first.
fn history_rows(history: &[Diagnostic]) -> impl Iterator<Item = [String; 4]> {
    history.iter().map(|record| {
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_request_is_the_first_row() {
        let record = |endpoint: &str| Diagnostic {
            id: endpoint.into(),
            method: "GET".into(),
            endpoint: endpoint.into(),
            status: None,
            operation: None,
            error_message: None,
            rate_limit: None,
        };
        let history = [record("newest"), record("oldest")];
        let requests: Vec<_> = history_rows(&history).map(|row| row[1].clone()).collect();
        assert_eq!(requests, ["newest", "oldest"]);
    }
}
