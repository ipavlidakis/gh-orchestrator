use super::{
    Auth, Feed, diagnostics::stop_diagnostics, github_cli, malformed, session::schedule_restore,
};
use crate::{dispatch, notifications};
use gh_backend::{Message, Scope, ScopeId, category_tag, dashboard as wire};
use gpui::App;
use platform_composition_core::{
    dashboard::{BackendFailure, DashboardReference, DashboardScope, DashboardSnapshot, RequestId},
    frontend::{BackendStatus, Event},
    settings::Settings,
};
use serde_json::{Value, json};
use uuid::Uuid;

pub fn record_notification_settings(
    composition: &crate::Composition,
    previous: &Settings,
    _cx: &mut App,
) -> bool {
    let mut shell = composition.borrow_mut();
    let shell = &mut *shell;
    let current = shell.frontend.settings();
    let changed = shell.backend.notifications.record(previous, current);
    if changed {
        notifications::activate(None);
    }
    changed || current.repositories != previous.repositories
}

pub fn reconfigure_notifications(composition: &crate::Composition, cx: &mut App) {
    let mut shell = composition.borrow_mut();
    let Some(scope) = shell.backend.dashboard.as_ref().map(|feed| feed.portable) else {
        return;
    };
    let configuration = shell
        .backend
        .notifications
        .configuration(shell.frontend.settings());
    shell
        .backend
        .dashboard
        .as_mut()
        .expect("current feed")
        .configuration = Some(configuration);
    let ready = matches!(shell.frontend.backend_status(), BackendStatus::Ready(_));
    drop(shell);
    if ready {
        resume_dashboard(composition, scope, cx);
    }
}

pub fn watch(
    composition: &crate::Composition,
    scope: DashboardScope,
    _search_limit: u8,
    _polling_seconds: u16,
    cx: &mut App,
) {
    let mut shell = composition.borrow_mut();
    let Some(native) = shell.backend.open(Scope::Dashboard(scope.category)) else {
        drop(shell);
        end(composition, scope, BackendFailure::Unavailable, cx);
        return;
    };
    let dashboard_id = Uuid::new_v4();
    let configuration = shell
        .backend
        .notifications
        .configuration(shell.frontend.settings());
    shell.backend.dashboard = Some(Feed {
        portable: scope,
        native,
        sequence: 0,
        dashboard_id,
        configuration: Some(configuration),
        synchronizing: false,
    });
    drop(shell);
    resume_dashboard(composition, scope, cx);
}

pub(super) fn resume_dashboard(
    composition: &crate::Composition,
    scope: DashboardScope,
    cx: &mut App,
) {
    let mut shell = composition.borrow_mut();
    let backend = &mut shell.backend;
    let Some(feed) = &backend.dashboard else {
        return;
    };
    if feed.portable != scope || backend.applying_configuration {
        return;
    }
    let Some(configuration) = feed.configuration.clone() else {
        // Same-helper replay retains the acknowledged configuration and feed.
        drop(shell);
        synchronize(composition, scope, false, cx);
        return;
    };
    // The host serializes configuration against its admitted physical context.
    // Let an existing operation finish before sending the most recent scope.
    let accepted = backend.submit(
        ScopeId::ROOT,
        Some(scope.authority),
        gh_backend::settings::configure_notifications(
            configuration.id,
            configuration.scope,
            &configuration.retired,
            &configuration.settings,
            feed.dashboard_id,
            category_tag(scope.category),
        ),
        move |composition, _, reply, cx| configured(composition, scope, &configuration, reply, cx),
    );
    if accepted.is_some() {
        backend.applying_configuration = true;
    } else {
        drop(shell);
        end(composition, scope, BackendFailure::Unavailable, cx);
    }
}

fn configured(
    composition: &crate::Composition,
    scope: DashboardScope,
    configuration: &notifications::Configuration,
    reply: Message,
    cx: &mut App,
) {
    if matches!(reply, Message::Prompt(_)) {
        return;
    }
    let mut shell = composition.borrow_mut();
    let backend = &mut shell.backend;
    backend.applying_configuration = false;
    if matches!(backend.auth, Some((_, Auth::SignOut))) {
        return;
    }
    let Some(feed) = &mut backend.dashboard else {
        return;
    };
    let current = feed.portable;
    let latest = scope == current
        && feed
            .configuration
            .as_ref()
            .is_some_and(|pending| pending.id == configuration.id);
    match reply {
        Message::Success(_) => {
            let activate = backend.notifications.acknowledge(configuration);
            if latest {
                feed.configuration = None;
            }
            drop(shell);
            if latest {
                notifications::activate(activate);
            }
            resume_dashboard(composition, current, cx);
        }
        Message::Failure(error) if latest => {
            drop(shell);
            end(composition, current, error, cx);
        }
        Message::Failure(_) => {
            drop(shell);
            resume_dashboard(composition, current, cx);
        }
        Message::Prompt(_) => unreachable!(),
    }
}

pub fn stop(composition: &crate::Composition, scope: DashboardScope, cx: &mut App) {
    if let Some(native) = native_scope(composition, scope, cx) {
        let backend = &mut composition.borrow_mut().backend;
        backend.dashboard = None;
        backend.close(native);
    }
}

fn native_scope(
    composition: &crate::Composition,
    scope: DashboardScope,
    _cx: &App,
) -> Option<ScopeId> {
    composition
        .borrow()
        .backend
        .dashboard
        .as_ref()
        .filter(|feed| feed.portable == scope)
        .map(|feed| feed.native)
}

fn end(
    composition: &crate::Composition,
    scope: DashboardScope,
    failure: BackendFailure,
    cx: &mut App,
) {
    if native_scope(composition, scope, cx).is_none()
        && composition.borrow().backend.dashboard.is_some()
    {
        return;
    }
    match failure {
        BackendFailure::AuthenticationRequired => {
            stop_diagnostics(composition, cx);
            if github_cli::reread_after_rejection(composition, cx) {
                return;
            }
            composition.borrow_mut().account = None;
            dispatch(
                composition,
                Event::BackendChanged(BackendStatus::SignedOut),
                cx,
            );
            github_cli::check_first(composition, cx);
        }
        BackendFailure::StaleReference | BackendFailure::Unavailable
            if native_scope(composition, scope, cx).is_some() =>
        {
            dispatch(
                composition,
                Event::BackendChanged(BackendStatus::Reconnecting(scope.authority)),
                cx,
            );
            schedule_restore(composition, scope.authority, cx);
        }
        error => dispatch(
            composition,
            Event::DashboardEnded {
                scope,
                failure: error,
            },
            cx,
        ),
    }
}

fn synchronize(composition: &crate::Composition, scope: DashboardScope, wait: bool, cx: &mut App) {
    let Some(native) = native_scope(composition, scope, cx) else {
        return;
    };
    let mut shell = composition.borrow_mut();
    let backend = &mut shell.backend;
    let feed = backend.dashboard.as_mut().expect("current feed");
    if feed.synchronizing {
        return;
    }
    feed.synchronizing = true;
    let accepted = backend.submit(
        native,
        Some(scope.authority),
        json!({ "synchronize": { "wait": wait } }),
        move |composition, _, message, cx| {
            if native_scope(composition, scope, cx).is_none() {
                return;
            }
            if matches!(message, Message::Prompt(_)) {
                return;
            }
            composition
                .borrow_mut()
                .backend
                .dashboard
                .as_mut()
                .expect("current feed")
                .synchronizing = false;
            match message {
                Message::Success(reply) => {
                    let change = &reply.reply["feed"];
                    if change.pointer("/_0/changed").and_then(Value::as_bool) == Some(true) {
                        let decoded = serde_json::from_value::<wire::Snapshot>(
                            change
                                .pointer("/_0/snapshot/dashboard/_0")
                                .cloned()
                                .unwrap_or(Value::Null),
                        )
                        .and_then(|snapshot| {
                            serde_json::from_value::<Vec<wire::Reference>>(
                                change["dashboardReferences"].clone(),
                            )
                            .map(|handles| snapshot.portable(&handles))
                        });
                        match decoded {
                            Ok(Some(snapshot)) => {
                                let mut shell = composition.borrow_mut();
                                let feed = shell.backend.dashboard.as_mut().expect("current feed");
                                feed.sequence += 1;
                                let sequence = feed.sequence;
                                if matches!(snapshot, DashboardSnapshot::Ready { .. }) {
                                    shell.backend.reread_github_cli = false;
                                }
                                drop(shell);
                                dispatch(
                                    composition,
                                    Event::DashboardUpdate {
                                        scope,
                                        sequence,
                                        snapshot,
                                    },
                                    cx,
                                );
                            }
                            Ok(None) => {
                                end(
                                    composition,
                                    scope,
                                    BackendFailure::AuthenticationRequired,
                                    cx,
                                );
                                return;
                            }
                            Err(_) => {
                                dispatch(
                                    composition,
                                    Event::DashboardEnded {
                                        scope,
                                        failure: malformed(),
                                    },
                                    cx,
                                );
                                return;
                            }
                        }
                    }
                    synchronize(composition, scope, true, cx);
                }
                Message::Failure(error) => end(composition, scope, error, cx),
                Message::Prompt(_) => {}
            }
        },
    );
    if accepted.is_none() {
        shell
            .backend
            .dashboard
            .as_mut()
            .expect("current feed")
            .synchronizing = false;
        drop(shell);
        end(composition, scope, BackendFailure::Unavailable, cx);
    }
}

pub fn refresh(
    composition: &crate::Composition,
    id: RequestId,
    scope: DashboardScope,
    cx: &mut App,
) {
    let request =
        json!({ "refresh": { "_0": category_tag(scope.category), "afterMutation": false } });
    read(
        composition,
        id,
        scope,
        request,
        move |composition, reply, cx| {
            dispatch(
                composition,
                Event::RefreshFinished {
                    id,
                    result: reply.map(|_| ()),
                },
                cx,
            );
        },
        cx,
    );
}

pub fn checks(
    composition: &crate::Composition,
    id: RequestId,
    scope: DashboardScope,
    reference: DashboardReference,
    limit: u8,
    cx: &mut App,
) {
    let request = json!({ "dashboardChecks": { "reference": Uuid::from_bytes(reference.0), "limit": limit } });
    read(
        composition,
        id,
        scope,
        request,
        move |composition, reply, cx| {
            let result = reply.and_then(|reply| {
                serde_json::from_value::<wire::Details>(
                    reply
                        .pointer("/read/_0/dashboard/_0/checks/_0")
                        .cloned()
                        .unwrap_or(Value::Null),
                )
                .map(wire::Details::portable)
                .map_err(|_| malformed())
            });
            dispatch(composition, Event::ChecksFinished { id, result }, cx);
        },
        cx,
    );
}

fn read(
    composition: &crate::Composition,
    id: RequestId,
    scope: DashboardScope,
    request: Value,
    callback: impl Fn(&crate::Composition, Result<Value, BackendFailure>, &mut App) + Clone + 'static,
    cx: &mut App,
) {
    if let Some(native) = native_scope(composition, scope, cx) {
        let consume = callback.clone();
        let backend = &mut composition.borrow_mut().backend;
        if let Some(request) = backend.submit(
            native,
            Some(scope.authority),
            request,
            move |composition, _, reply, cx| {
                if let Message::Prompt(_) = reply {
                    return;
                }
                composition.borrow_mut().backend.reads.remove(&id.0);
                let result = match reply {
                    Message::Success(reply) => Ok(reply.reply),
                    Message::Failure(error) => Err(error),
                    Message::Prompt(_) => unreachable!(),
                };
                consume(composition, result, cx);
            },
        ) {
            backend.reads.insert(id.0, request);
            return;
        }
    }
    callback(composition, Err(BackendFailure::Unavailable), cx);
}

pub fn cancel(composition: &crate::Composition, id: RequestId, _cx: &mut App) {
    let backend = &mut composition.borrow_mut().backend;
    if let Some(request) = backend.reads.remove(&id.0) {
        backend.cancel(request);
    }
}
