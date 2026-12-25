use super::{Pane, Settings, notifications};
use crate::{Shell, backend, dispatch, failure, notifications as native_notifications};
use gh_rust_frontend::frontend::{BackendStatus, Event};
use gpui::{App, Context, Window};

impl Settings {
    pub(super) fn select_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if self.pane != pane {
            self.notification_focus.reset();
        }
        self.pane = pane;
        let handle = cx.global::<Shell>().settings;
        cx.defer(move |cx| {
            if let Some(window) = handle {
                window
                    .update(cx, |settings, window, cx| {
                        settings.update_notification_toolbar(window);
                        settings.load_selected_notifications(cx);
                    })
                    .ok();
            }
        });
        cx.notify();
    }

    fn update_notification_toolbar(&self, window: &Window) {
        native_notifications::toolbar(
            window,
            (self.pane == Pane::Notifications).then(|| self.notifications.search_text()),
        );
    }

    fn load_selected_notifications(&mut self, cx: &mut Context<Self>) {
        if self.pane != Pane::Notifications {
            return;
        }
        let settings = cx.global::<Shell>().frontend.settings();
        let queries = [
            self.notifications.selected_workflows(settings),
            self.notifications.selected_jobs(settings),
        ];
        for query in queries.into_iter().flatten() {
            self.load_notification_catalog(query, cx);
        }
    }

    pub(super) fn notification_action(
        &mut self,
        action: notifications::Action,
        cx: &mut Context<Self>,
    ) {
        use notifications::Action;
        match action {
            Action::RepositoryMenu(repository) => {
                cx.defer(move |_| native_notifications::repository_menu(&repository.id()))
            }
            Action::RequestPermission => native_notifications::permission(true),
            Action::SystemSettings => native_notifications::system_settings(),
            Action::Load(query) => self.load_notification_catalog(query, cx),
            action => {
                if let Some(change) = self
                    .notifications
                    .apply(action, cx.global::<Shell>().frontend.settings())
                {
                    dispatch(Event::ChangeSettings(change), cx);
                }
                self.load_selected_notifications(cx);
            }
        }
        cx.notify();
    }

    fn load_notification_catalog(&mut self, query: notifications::Query, cx: &mut Context<Self>) {
        let Some(id) = self.notifications.begin(&query) else {
            return;
        };
        let view = cx.entity().downgrade();
        let request = query.clone();
        cx.defer(move |cx| {
            let finish = move |result, cx: &mut App| {
                view.update(cx, |settings, cx| {
                    settings.notifications.finish(&query, id, result);
                    cx.notify();
                })
                .ok();
            };
            #[cfg(feature = "render-fixture")]
            if cx.global::<Shell>().synthetic {
                finish(Ok(notifications::fixture_catalog(&request)), cx);
                return;
            }
            if !matches!(
                cx.global::<Shell>().frontend.backend_status(),
                BackendStatus::Ready(_)
            ) {
                finish(
                    Err("Sign in to GitHub to load repositories and workflows.".into()),
                    cx,
                );
                return;
            }
            backend::notification_catalog(
                request,
                move |result, cx| {
                    finish(result.map_err(|error| failure::failure(&error)), cx);
                },
                cx,
            );
        });
    }
}

pub fn notification_event(event: i32, value: &str, cx: &mut App) {
    use notifications::{Permission, Query};
    match event {
        0 => {
            cx.global_mut::<Shell>().notification_permission = match value {
                "needed" => Permission::Needed,
                "denied" => Permission::Denied,
                "allowed" => Permission::Allowed,
                "quiet" => Permission::Quiet,
                "session" => Permission::Session,
                _ => Permission::Unknown,
            };
        }
        2 => {
            cx.global_mut::<Shell>().notification_permission = Permission::Failed(value.to_owned())
        }
        3 | 4 => {
            if let Some(handle) = cx.global::<Shell>().settings {
                handle
                    .update(cx, |settings, _, cx| {
                        let query = if event == 3 {
                            settings.notifications.search(value)
                        } else {
                            Some(Query::Repositories)
                        };
                        if let Some(query) = query {
                            settings.load_notification_catalog(query, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            }
        }
        5 => {
            if let Some(handle) = cx.global::<Shell>().settings {
                handle
                    .update(cx, |settings, _, cx| {
                        let repository = cx
                            .global::<Shell>()
                            .frontend
                            .settings()
                            .repositories
                            .iter()
                            .find(|repo| repo.id() == value)
                            .cloned();
                        if let Some(repository) = repository {
                            settings.notification_action(
                                notifications::Action::ConfirmRemoval(repository),
                                cx,
                            );
                        }
                    })
                    .ok();
            }
        }
        _ => return,
    }
    cx.refresh_windows();
}

pub fn notification_session_changed(previous: BackendStatus, cx: &mut App) {
    let current = cx.global::<Shell>().frontend.backend_status();
    if &previous == current {
        return;
    }
    let authority = |status: &BackendStatus| match status {
        BackendStatus::Ready(authority) | BackendStatus::Reconnecting(authority) => {
            Some(*authority)
        }
        _ => None,
    };
    let changed = authority(&previous) != authority(current);
    if changed {
        native_notifications::activate(None);
    }
    if let Some(handle) = cx.global::<Shell>().settings {
        // A session event can coincide with a Settings action. Apply to the window on the next turn.
        cx.defer(move |cx| {
            handle
                .update(cx, |settings, _, cx| {
                    if changed {
                        settings.notifications.invalidate_catalogs();
                    }
                    settings.load_selected_notifications(cx);
                    cx.notify();
                })
                .ok();
        });
    }
}

#[cfg(feature = "render-fixture")]
pub fn fixture_select(cx: &mut App) {
    if let Some(window) = cx.global::<Shell>().settings {
        window
            .update(cx, |settings, _, cx| {
                settings.select_pane(Pane::Notifications, cx)
            })
            .ok();
    }
}
