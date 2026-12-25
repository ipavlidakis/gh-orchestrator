use super::{Pane, Settings, notifications};
use crate::{backend, dispatch, failure, notifications as native_notifications};
use gpui::{App, Context, Window};
use platform_composition_core::frontend::{BackendStatus, Event};

impl Settings {
    pub(super) fn select_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if self.navigation.select(pane) {
            self.notification_focus.reset();
            let index = Pane::ALL.iter().position(|item| *item == pane);
            if let Some(index) =
                index.filter(|index| self.sidebar.read(cx).selected() != Some(*index))
            {
                self.sidebar
                    .update(cx, |sidebar, cx| sidebar.select(index, cx));
            }
        }
        let handle = self.composition.borrow().settings;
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
            (self.navigation.selected() == Pane::Notifications)
                .then(|| self.notifications.search_text()),
        );
    }

    fn load_selected_notifications(&mut self, cx: &mut Context<Self>) {
        if self.navigation.selected() != Pane::Notifications {
            return;
        }
        let queries = {
            let state = self.composition.borrow();
            let settings = state.frontend.settings();
            [
                self.notifications.selected_workflows(settings),
                self.notifications.selected_jobs(settings),
            ]
        };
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
                let change = self
                    .notifications
                    .apply(action, self.composition.borrow().frontend.settings());
                if let Some(change) = change {
                    dispatch(&self.composition, Event::ChangeSettings(change), cx);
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
        let composition = self.composition.clone();
        cx.defer(move |cx| {
            let finish = move |result, cx: &mut App| {
                view.update(cx, |settings, cx| {
                    settings.notifications.finish(&query, id, result);
                    cx.notify();
                })
                .ok();
            };
            #[cfg(feature = "render-fixture")]
            if composition.borrow().synthetic {
                finish(Ok(notifications::fixture_catalog(&request)), cx);
                return;
            }
            if !matches!(
                composition.borrow().frontend.backend_status(),
                BackendStatus::Ready(_)
            ) {
                finish(
                    Err("Sign in to GitHub to load repositories and workflows.".into()),
                    cx,
                );
                return;
            }
            backend::notification_catalog(
                &composition,
                request,
                move |result, cx| {
                    finish(result.map_err(|error| failure::failure(&error)), cx);
                },
                cx,
            );
        });
    }
}

pub fn notification_event(
    composition: &crate::Composition,
    event: notifications_feature_macos::Event<'_>,
    cx: &mut App,
) {
    use notifications_feature_macos::Event as NativeEvent;
    match event {
        NativeEvent::Permission(permission) => {
            composition.borrow_mut().notification_permission = permission;
        }
        NativeEvent::Search(_) | NativeEvent::Browse => {
            let handle = composition.borrow().settings;
            if let Some(handle) = handle {
                handle
                    .update(cx, |settings, _, cx| {
                        let query = match event {
                            NativeEvent::Search(value) => settings.notifications.search(value),
                            _ => Some(notifications::Query::Repositories),
                        };
                        if let Some(query) = query {
                            settings.load_notification_catalog(query, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            }
        }
        NativeEvent::Remove(value) => {
            let handle = composition.borrow().settings;
            if let Some(handle) = handle {
                handle
                    .update(cx, |settings, _, cx| {
                        let repository = composition
                            .borrow()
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
        NativeEvent::Clicked(_) => return,
    }
    cx.refresh_windows();
}

pub fn notification_session_changed(
    composition: &crate::Composition,
    previous: BackendStatus,
    cx: &mut App,
) {
    let current = composition.borrow().frontend.backend_status().clone();
    if previous == current {
        return;
    }
    let authority = |status: &BackendStatus| match status {
        BackendStatus::Ready(authority) | BackendStatus::Reconnecting(authority) => {
            Some(*authority)
        }
        _ => None,
    };
    let changed = authority(&previous) != authority(&current);
    if changed {
        native_notifications::activate(None);
    }
    let handle = composition.borrow().settings;
    if let Some(handle) = handle {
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
pub fn fixture_select(composition: &crate::Composition, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| {
                settings.select_pane(Pane::Notifications, cx)
            })
            .ok();
    }
}
