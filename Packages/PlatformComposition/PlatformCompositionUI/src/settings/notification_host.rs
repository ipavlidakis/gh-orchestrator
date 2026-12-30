use super::{Pane, Settings, notifications};
use crate::{
    Composition, backend, dispatch, failure, notifications as native_notifications, platform,
};
use gpui::{App, Context, Window};
use platform_composition_core::frontend::{BackendStatus, Event};
use std::sync::atomic::{AtomicU64, Ordering};

static REMOVAL_TICKETS: AtomicU64 = AtomicU64::new(1);

fn catalog_backend_failure(status: &BackendStatus) -> Option<String> {
    match status {
        BackendStatus::Ready(_) | BackendStatus::Starting | BackendStatus::Reconnecting(_) => None,
        BackendStatus::SignedOut => {
            Some("Connect GitHub CLI under Settings → GitHub, then retry.".into())
        }
        BackendStatus::Failed(error) => Some(failure::failure(error)),
    }
}

fn prepare_catalog(
    pane: &mut notifications::Pane,
    query: &notifications::Query,
    id: u64,
    status: &BackendStatus,
    synthetic: bool,
) -> bool {
    if !synthetic && let Some(message) = catalog_backend_failure(status) {
        pane.finish(query, id, Err(message));
        return false;
    }
    pane.prepare_submission(
        query,
        id,
        synthetic || matches!(status, BackendStatus::Ready(_)),
    )
}

impl Settings {
    pub(super) fn select_pane(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if self.navigation.select(pane) {
            self.notification_generation = self.notification_generation.wrapping_add(1);
            self.removal_ticket = None;
            self.notifications.retire_queued_catalogs();
            self.notification_focus.reset();
        }
        let handle = self.composition.borrow().settings;
        cx.defer(move |cx| {
            if let Some(window) = handle {
                window
                    .update(cx, |settings, window, cx| {
                        settings.update_notification_toolbar(window);
                        settings.load_discovery(cx);
                        settings.load_selected_notifications(cx);
                    })
                    .ok();
            }
        });
        cx.notify();
    }

    pub(crate) fn update_notification_toolbar(&self, window: &Window) {
        if !platform::shell().native_features() {
            return;
        }
        native_notifications::toolbar(
            window,
            (self.navigation.selected() == Pane::Notifications)
                .then(|| self.notifications.search_text()),
        );
    }

    fn load_discovery(&mut self, cx: &mut Context<Self>) {
        if self.navigation.selected() == Pane::Notifications {
            let search = self.notifications.search_text().to_owned();
            if let Some(query) = self.notifications.search(&search) {
                self.load_notification_catalog(query, cx);
            }
        }
    }

    fn load_selected_notifications(&mut self, cx: &mut Context<Self>) {
        if self.navigation.selected() != Pane::Notifications {
            return;
        }
        let composition = self.composition.borrow();
        let frontend = &composition.frontend;
        let settings = frontend.settings();
        let resumable = if matches!(frontend.backend_status(), BackendStatus::Ready(_)) {
            self.notifications.resumable_catalogs(settings)
        } else {
            Vec::new()
        };
        // Only the pane with native features has the workflow and job filters.
        let queries = [
            platform::shell()
                .native_features()
                .then(|| self.notifications.selected_workflows(settings))
                .flatten(),
            platform::shell()
                .native_features()
                .then(|| self.notifications.selected_jobs(settings))
                .flatten(),
        ];
        drop(composition);
        for query in queries.into_iter().flatten().chain(resumable) {
            self.load_notification_catalog(query, cx);
        }
    }

    /// The text of the drawn search field changed.
    pub(super) fn search_repositories(&mut self, value: &str, cx: &mut Context<Self>) {
        if self.navigation.selected() != Pane::Notifications {
            return;
        }
        if let Some(query) = self.notifications.search(value) {
            self.load_notification_catalog(query, cx);
        }
        cx.notify();
    }

    pub(super) fn notification_action(
        &mut self,
        action: notifications::Action,
        cx: &mut Context<Self>,
    ) {
        use notifications::Action;
        if self.navigation.selected() != Pane::Notifications {
            return;
        }
        match action {
            Action::FocusSearch if self.search.is_some() => {
                let handle = self.composition.borrow().settings;
                let focus = self.search.as_ref().expect("a drawn field").focus_handle();
                cx.defer(move |cx| {
                    if let Some(handle) = handle {
                        handle
                            .update(cx, |_, window, cx| window.focus(&focus, cx))
                            .ok();
                    }
                });
            }
            // A drawn list has no system menu for a row: ask to remove it.
            Action::RepositoryMenu(repository) if self.search.is_some() => {
                self.notification_action(Action::ConfirmRemoval(repository), cx)
            }
            Action::FocusSearch => {
                let handle = self.composition.borrow().settings;
                cx.defer(move |cx| {
                    if let Some(handle) = handle {
                        handle
                            .update(cx, |view, window, _| {
                                if view.navigation.selected() == Pane::Notifications {
                                    native_notifications::focus_search(window);
                                }
                            })
                            .ok();
                    }
                });
            }
            Action::RepositoryMenu(repository) => {
                let ticket = REMOVAL_TICKETS.fetch_add(1, Ordering::Relaxed);
                self.removal_ticket = Some(ticket);
                native_notifications::repository_menu(&format!("{ticket}:{}", repository.id()));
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
        if !self
            .notifications
            .can_load(&query, self.composition.borrow().frontend.settings())
        {
            return;
        }
        let Some(id) = self.notifications.begin(&query) else {
            return;
        };
        let view = cx.entity().downgrade();
        let request = query.clone();
        let generation = self.notification_generation;
        let composition = self.composition.clone();
        let (origin, source) = {
            let state = composition.borrow();
            (state.frontend.backend_status().authority(), state.settings)
        };
        cx.defer(move |cx| {
            let current = composition.borrow().settings;
            let source_matches =
                source.map(|handle| handle.window_id()) == current.map(|handle| handle.window_id());
            #[cfg(feature = "render-fixture")]
            let synthetic = composition.borrow().synthetic;
            #[cfg(not(feature = "render-fixture"))]
            let synthetic = false;
            let allowed = view
                .update(cx, |settings, cx| {
                    let state = composition.borrow();
                    let frontend = &state.frontend;
                    let active = settings.notifications.is_queued(&query, id);
                    let valid = active
                        && source_matches
                        && settings.navigation.selected() == Pane::Notifications
                        && settings.notification_generation == generation
                        && frontend.backend_status().authority() == origin
                        && settings.notifications.can_load(&query, frontend.settings());
                    if !valid {
                        if active {
                            settings.notifications.retire(&query, id);
                            cx.notify();
                        }
                        return false;
                    }
                    let submitted = prepare_catalog(
                        &mut settings.notifications,
                        &query,
                        id,
                        frontend.backend_status(),
                        synthetic,
                    );
                    cx.notify();
                    submitted
                })
                .unwrap_or(false);
            if !allowed {
                return;
            }

            let delivery = std::rc::Rc::downgrade(&composition);
            let finish = move |result, cx: &mut App| {
                let Some(delivery) = delivery.upgrade() else {
                    return;
                };
                view.update(cx, |settings, cx| {
                    let current = delivery.borrow().frontend.backend_status().authority() == origin;
                    if !current {
                        settings.notifications.retire(&query, id);
                    } else if let Some(add) = settings.notifications.finish(&query, id, result) {
                        settings.notification_action(add, cx);
                    }
                    cx.notify();
                })
                .ok();
            };
            #[cfg(feature = "render-fixture")]
            if synthetic {
                finish(Ok(notifications::fixture_catalog(&request)), cx);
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

#[cfg(target_os = "macos")]
pub fn notification_event(
    composition: &Composition,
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
                        if settings.navigation.selected() != Pane::Notifications {
                            return;
                        }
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
            let Some((ticket, value)) = value.split_once(':') else {
                return;
            };
            let Ok(ticket) = ticket.parse::<u64>() else {
                return;
            };
            let handle = composition.borrow().settings;
            if let Some(handle) = handle {
                handle
                    .update(cx, |settings, _, cx| {
                        if settings.removal_ticket != Some(ticket) {
                            return;
                        }
                        settings.removal_ticket = None;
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
        NativeEvent::SelectSettingsPane(index) => {
            let handle = composition.borrow().settings;
            if let (Some(handle), Some(&pane)) = (handle, Pane::ALL.get(index)) {
                handle
                    .update(cx, |settings, _, cx| settings.select_pane(pane, cx))
                    .ok();
            }
        }
        NativeEvent::Clicked(_) => return,
    }
    cx.refresh_windows();
}

pub fn notification_session_changed(
    composition: &Composition,
    previous: BackendStatus,
    cx: &mut App,
) {
    let current = composition.borrow().frontend.backend_status().clone();
    if previous == current {
        return;
    }
    let changed = previous.authority() != current.authority();
    if changed {
        native_notifications::activate(None);
    }
    let handle = composition.borrow().settings;
    if let Some(handle) = handle {
        let composition = composition.clone();
        // A session event can coincide with a Settings action. Apply to the window on the next turn.
        cx.defer(move |cx| {
            handle
                .update(cx, |settings, _, cx| {
                    let status = composition.borrow().frontend.backend_status().clone();
                    let terminal = catalog_backend_failure(&status);
                    let ready = matches!(status, BackendStatus::Ready(_));
                    if changed {
                        settings.removal_ticket = None;
                        if terminal.is_some() || (previous == BackendStatus::Starting && ready) {
                            settings.notifications.retain_waiting_catalogs();
                        } else {
                            settings.notifications.invalidate_catalogs();
                        }
                    }
                    if let Some(message) = terminal {
                        settings.notifications.fail_waiting_catalogs(&message);
                    }
                    if ready {
                        settings.load_discovery(cx);
                        settings.load_selected_notifications(cx);
                    }
                    cx.notify();
                })
                .ok();
        });
    }
}

#[cfg(feature = "render-fixture")]
pub fn fixture_select(composition: &Composition, pane: Pane, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| settings.select_pane(pane, cx))
            .ok();
    }
}

#[cfg(feature = "render-fixture")]
pub fn fixture_catalog_failure(composition: &Composition, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| {
                let query = notifications::Query::Repositories;
                if let Some(id) = settings.notifications.begin(&query) {
                    settings.notifications.finish(
                        &query,
                        id,
                        Err("GitHub repository discovery failed.".into()),
                    );
                    cx.notify();
                }
            })
            .ok();
    }
}

#[cfg(feature = "render-fixture")]
pub fn fixture_scroll(composition: &Composition, offset: f32, cx: &mut App) {
    let window = composition.borrow().settings;
    if let Some(window) = window {
        window
            .update(cx, |settings, _, cx| {
                settings
                    .notification_focus
                    .scroll
                    .set_offset(gpui::point(gpui::px(0.), gpui::px(-offset)));
                cx.notify();
            })
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notifications_feature_core::Load;
    use platform_composition_core::dashboard::{Authority, BackendFailure};
    use platform_composition_core::settings::SettingsDocument;

    #[test]
    fn empty_query_refresh_routes_terminal_status_to_retry() {
        let mut pane = notifications::Pane::default();
        let query = notifications::Query::Repositories;
        for status in [
            BackendStatus::SignedOut,
            BackendStatus::Failed(BackendFailure::Unavailable),
        ] {
            assert!(status.authority().is_none());
            assert!(pane.search_text().is_empty());
            let id = pane.begin(&query).unwrap();
            assert!(!prepare_catalog(&mut pane, &query, id, &status, false));
            assert!(matches!(pane.catalog(""), Some(Load::Failed(message)) if !message.is_empty()));
        }
        let id = pane.begin(&query).unwrap();
        assert!(!prepare_catalog(
            &mut pane,
            &query,
            id,
            &BackendStatus::Starting,
            false
        ));
        pane.fail_waiting_catalogs(&catalog_backend_failure(&BackendStatus::SignedOut).unwrap());
        assert!(matches!(pane.catalog(""), Some(Load::Failed(_))));
    }

    #[test]
    fn same_authority_reconnect_submits_empty_query_refresh_once() {
        let mut pane = notifications::Pane::default();
        let query = notifications::Query::Repositories;
        let account = Authority([1; 16]);
        let id = pane.begin(&query).unwrap();
        assert!(!prepare_catalog(
            &mut pane,
            &query,
            id,
            &BackendStatus::Reconnecting(account),
            false
        ));
        let settings = SettingsDocument::decode(b"{}").unwrap();
        assert_eq!(pane.resumable_catalogs(settings.settings()).len(), 1);
        let id = pane.begin(&query).unwrap();
        assert!(prepare_catalog(
            &mut pane,
            &query,
            id,
            &BackendStatus::Ready(account),
            false
        ));
        pane.retire_queued_catalogs();
        assert!(pane.begin(&query).is_none());
    }
}
