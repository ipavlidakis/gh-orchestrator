mod notification_focus;
mod notification_host;
pub(crate) mod notifications;
#[cfg(feature = "render-fixture")]
pub use notification_host::fixture_select;
pub use notification_host::{notification_event, notification_session_changed};

use crate::{Shell, dashboard::auth_panel, dispatch, platform};
use gh_design_system::*;
use gh_rust_frontend::{
    frontend::Event,
    settings::{OpenDestination, QueryLimit, SettingsChange},
};
use gpui::{App, Context, Div, FocusHandle, FontWeight, Role, Window, prelude::*, px};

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
        Sidebar::surface(p, 212.)
            .h_full()
            .border_r_1()
            .border_color(p.separator)
            .child(
                WindowChrome::row()
                    .child(WindowChrome::traffic_light_lane())
                    .child(WindowChrome::drag_region().flex_1()),
            )
            .child(
                column().p_3().children(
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
                ),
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
                    |value, cx| apply(SettingsChange::PollingSeconds(value), cx),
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
                            move |value, cx| apply(SettingsChange::QueryLimit(limit, value), cx),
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
        let p = platform::palette(window);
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
            .overflow_y_scroll()
            .when(self.pane == Pane::Notifications, |page| {
                page.track_scroll(&self.notification_focus.scroll)
            })
            .px(px(spacing::CONTENT_INSET))
            .py(px(24.))
            .gap(px(spacing::CONTENT_GAP))
            .min_h_0()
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
                .text_color(p.foreground)
                .text_size(px(typography::BODY))
                .child(self.sidebar(p, cx))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .gap_0()
                        .bg(p.content)
                        .child(
                            WindowChrome::row()
                                .px(px(spacing::CONTENT_INSET))
                                .child(
                                    WindowChrome::title(title, p)
                                        .text_size(px(typography::PAGE_TITLE)),
                                )
                                .child(WindowChrome::drag_region().flex_1()),
                        )
                        .child(details),
                ),
            &self.focus,
            cx,
        )
    }
}

fn apply(change: SettingsChange, cx: &mut App) {
    dispatch(Event::ChangeSettings(change), cx)
}

fn change(change: SettingsChange) -> impl Fn(&mut App) + Clone + 'static {
    move |cx| apply(change.clone(), cx)
}
