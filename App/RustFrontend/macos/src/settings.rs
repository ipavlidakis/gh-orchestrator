mod notification_focus;
mod notification_host;
pub(crate) mod notifications;
#[cfg(feature = "render-fixture")]
pub use notification_host::fixture_select;
pub use notification_host::{notification_event, notification_session_changed};

use crate::{Shell, dashboard::auth_panel, dispatch, ui::*};
use gh_rust_frontend::{
    frontend::Event,
    settings::{OpenDestination, QueryLimit, SettingsChange},
};
use gpui::{
    App, Context, Div, FocusHandle, FontWeight, Role, SharedString, Window, div, prelude::*, px,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    General,
    Account,
    Notifications,
    Diagnostics,
}

pub struct Settings {
    pane: Pane,
    focus: FocusHandle,
    notifications: notifications::Pane,
    notification_focus: notification_focus::NotificationFocus,
}

impl Settings {
    pub fn new(focus: FocusHandle) -> Self {
        Self {
            pane: Pane::General,
            focus,
            notifications: notifications::Pane::default(),
            notification_focus: notification_focus::NotificationFocus::default(),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        focus_first(&self.focus, window, cx);
    }

    pub fn show_general(&mut self, cx: &mut Context<Self>) {
        self.pane = Pane::General;
        cx.notify();
    }

    fn sidebar(&self, p: Palette, cx: &Context<Self>) -> Div {
        column()
            .w(px(212.))
            .size_full()
            .w(px(212.))
            .flex_shrink_0()
            .p_3()
            .border_r_1()
            .border_color(p.border)
            .bg(p.foreground.opacity(0.05))
            .children(
                [
                    (Pane::General, "General"),
                    (Pane::Account, "GitHub"),
                    (Pane::Notifications, "Notifications"),
                    (Pane::Diagnostics, "Diagnostics"),
                ]
                .into_iter()
                .map(|(pane, name)| {
                    let view = cx.entity().downgrade();
                    toggled(
                        control(name, name, p, move |cx| {
                            view.update(cx, |settings, cx| {
                                settings.select_pane(pane, cx);
                            })
                            .ok();
                        })
                        .justify_start()
                        .border_color(p.foreground.opacity(0.0))
                        .when(self.pane == pane, |item| {
                            item.bg(p.accent.opacity(0.12)).text_color(p.accent)
                        }),
                        self.pane == pane,
                        Role::RadioButton,
                    )
                }),
            )
    }

    fn general(shell: &Shell, p: Palette) -> Div {
        let settings = shell.frontend.settings();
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
                    SettingsChange::HideDockIcon(show_dock),
                    p,
                )),
            )
            .child(separator(p))
            .child(setting_row("Start at login", "", p).child(switch(
                "login",
                "Start at login",
                start_login,
                SettingsChange::StartAtLogin(!start_login),
                p,
            )))
            .child(separator(p))
            .child(
                setting_row("Automatically check for updates", "", p).child(switch(
                    "updates",
                    "Automatically check for updates",
                    auto_update,
                    SettingsChange::AutomaticallyCheckForUpdates(!auto_update),
                    p,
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
                                control(label, label, p, move |cx| {
                                    dispatch(
                                        Event::ChangeSettings(SettingsChange::OpenDestination(
                                            destination,
                                        )),
                                        cx,
                                    )
                                })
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
                    SettingsChange::PollingSeconds,
                    p,
                )),
            )
    }

    fn diagnostics(shell: &Shell, p: Palette) -> Div {
        let limits = shell.frontend.settings().query_limits;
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
                        setting_row(label, "", p).child(stepper(
                            label,
                            label,
                            i64::from(value),
                            1,
                            max,
                            1,
                            "",
                            move |value| SettingsChange::QueryLimit(limit, value),
                            p,
                        ))
                    },
                )),
            )
            .child(
                group("Request history", p)
                    .when(shell.diagnostics.is_empty(), |group| {
                        group.child(
                            label(
                                "No GitHub requests recorded in this session.",
                                12.5,
                                p.secondary,
                            )
                            .p_3(),
                        )
                    })
                    .children(shell.diagnostics.iter().rev().map(|record| {
                        let request = record
                            .operation
                            .clone()
                            .unwrap_or_else(|| format!("{} {}", record.method, record.endpoint));
                        let status = record.status.map_or_else(
                            || "No HTTP response".into(),
                            |code| format!("HTTP {code}"),
                        );
                        column()
                            .id(record.id.clone())
                            .p_3()
                            .border_t_1()
                            .border_color(p.border)
                            .child(
                                row()
                                    .justify_between()
                                    .child(
                                        label(request, 12.5, p.foreground)
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .child(label(status, 11.5, p.secondary)),
                            )
                            .when_some(record.rate_limit.as_ref(), |entry, quota| {
                                entry.child(label(
                                    format!("{} · {} remaining", quota.resource, quota.remaining),
                                    11.5,
                                    p.secondary,
                                ))
                            })
                            .when_some(record.error_message.clone(), |entry, error| {
                                entry.child(label(error, 12.5, p.warning))
                            })
                    })),
            )
    }
}

impl gpui::Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current();
        let shell = cx.global::<Shell>();
        let general = self.pane == Pane::General;
        let title = match self.pane {
            Pane::General => "General",
            Pane::Account => "GitHub",
            Pane::Notifications => "Notifications",
            Pane::Diagnostics => "Diagnostics",
        };
        let details = column()
            .id("settings-page")
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .when(self.pane == Pane::Notifications, |page| {
                page.track_scroll(&self.notification_focus.scroll)
            })
            .px(px(28.))
            .py(px(24.))
            .gap(px(20.))
            .child(label(title, 15., p.foreground).font_weight(FontWeight::SEMIBOLD))
            .when_some(shell.settings_read_error.as_ref(), |page, error| {
                page.child(label(error.clone(), 12.5, p.warning))
            })
            .when_some(
                shell
                    .frontend
                    .settings_error()
                    .filter(|_| shell.settings_read_error.is_none()),
                |page, error| {
                    page.child(row().child(label(error.to_owned(), 12.5, p.warning)).child(
                        control("retry-save", "Retry save", p, |cx| {
                            dispatch(Event::RetrySave, cx)
                        }),
                    ))
                },
            )
            .when(general, |page| {
                page.child(Self::general(shell, p))
                    .child(crate::updater::settings_panel(
                        cx.global::<crate::updater::Updates>(),
                        p,
                    ))
            })
            .when(self.pane == Pane::Account, |page| {
                page.child(
                    group("Account", p)
                        .children(auth_panel(shell, p, true).map(|section| section.p_3())),
                )
            })
            .when(self.pane == Pane::Notifications, |page| {
                let view = cx.entity().downgrade();
                page.child(self.notifications.render(
                    shell.frontend.settings(),
                    &shell.notification_permission,
                    &self.notification_focus.render(window, cx),
                    p,
                    move |action, cx| {
                        view.update(cx, |settings, cx| settings.notification_action(action, cx))
                            .ok();
                    },
                ))
            })
            .when(self.pane == Pane::Diagnostics, |page| {
                page.child(Self::diagnostics(shell, p))
            });
        root(
            row()
                .size_full()
                .gap_0()
                .bg(p.background)
                .text_color(p.foreground)
                .text_size(px(12.5))
                .child(self.sidebar(p, cx))
                .child(details),
            &self.focus,
            cx,
        )
    }
}

fn separator(p: Palette) -> Div {
    div().h(px(1.)).bg(p.border)
}

pub(crate) fn group(title: &str, p: Palette) -> Div {
    column()
        .gap_2()
        .child(label(title.to_uppercase(), 12., p.secondary).font_weight(FontWeight::SEMIBOLD))
        .child(div().h(px(1.)).bg(p.border))
}

pub(crate) fn setting_row(title: &str, subtitle: &str, p: Palette) -> Div {
    let title: SharedString = title.to_owned().into();
    let subtitle: SharedString = subtitle.to_owned().into();
    row()
        .min_h(px(39.))
        .px(px(14.))
        .py(px(4.))
        .bg(p.card)
        .rounded(px(7.))
        .child(
            column()
                .gap_1()
                .flex_1()
                .child(label(title, 12.5, p.foreground).font_weight(FontWeight::MEDIUM))
                .when(!subtitle.is_empty(), |title| {
                    title.child(label(subtitle, 11.5, p.secondary))
                }),
        )
}

fn switch(
    id: &'static str,
    title: &'static str,
    on: bool,
    change: SettingsChange,
    p: Palette,
) -> impl IntoElement {
    toggled(
        control(id, if on { "On" } else { "Off" }, p, move |cx| {
            dispatch(Event::ChangeSettings(change.clone()), cx)
        })
        .aria_label(title)
        .min_w(px(50.))
        .when(on, |button| {
            button.bg(p.accent.opacity(0.12)).text_color(p.accent)
        }),
        on,
        Role::Switch,
    )
}

#[allow(clippy::too_many_arguments)]
fn stepper(
    id: &'static str,
    title: &'static str,
    value: i64,
    min: i64,
    max: i64,
    step: i64,
    unit: &str,
    change: impl Fn(i64) -> SettingsChange + Clone + 'static,
    p: Palette,
) -> Div {
    let down = change.clone();
    row()
        .child(
            control(format!("{id}-down"), "−", p, move |cx| {
                dispatch(Event::ChangeSettings(down((value - step).max(min))), cx)
            })
            .aria_label(format!("Decrease {title}")),
        )
        .child(
            label(format!("{value}{unit}"), 12.5, p.foreground)
                .min_w(px(40.))
                .text_center(),
        )
        .child(
            control(format!("{id}-up"), "+", p, move |cx| {
                dispatch(Event::ChangeSettings(change((value + step).min(max))), cx)
            })
            .aria_label(format!("Increase {title}")),
        )
}
