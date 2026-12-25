use super::{Auth, Feed, diagnostics::stop_diagnostics, malformed, session::schedule_restore};
use crate::{Shell, dispatch, notifications};
use gh_backend::{Message, Scope, ScopeId, category_tag, dashboard as wire};
use gh_rust_frontend::{
    dashboard::{BackendFailure, DashboardReference, DashboardScope, RequestId},
    frontend::{BackendStatus, Event},
    settings::Settings,
};
use gpui::App;
use serde_json::{Value, json};
use uuid::Uuid;

pub fn record_notification_settings(previous: &Settings, cx: &mut App) -> bool {
    let shell = cx.global_mut::<Shell>();
    let current = shell.frontend.settings();
    let changed = shell.backend.notifications.record(previous, current);
    if changed {
        notifications::activate(None);
    }
    changed || current.repositories != previous.repositories
}

pub fn reconfigure_notifications(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let Some(feed) = &mut shell.backend.dashboard else {
        return;
    };
    let scope = feed.portable;
    feed.configuration = Some(
        shell
            .backend
            .notifications
            .configuration(shell.frontend.settings()),
    );
    if matches!(shell.frontend.backend_status(), BackendStatus::Ready(_)) {
        resume_dashboard(scope, cx);
    }
}

pub fn watch(scope: DashboardScope, _search_limit: u8, _polling_seconds: u16, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let Some(native) = shell.backend.open(Scope::Dashboard(scope.category)) else {
        end(scope, BackendFailure::Unavailable, cx);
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
    resume_dashboard(scope, cx);
}

pub(super) fn resume_dashboard(scope: DashboardScope, cx: &mut App) {
    let backend = &mut cx.global_mut::<Shell>().backend;
    let Some(feed) = &backend.dashboard else {
        return;
    };
    if feed.portable != scope || backend.applying_configuration {
        return;
    }
    let Some(configuration) = feed.configuration.clone() else {
        // Same-helper replay retains the acknowledged configuration and feed.
        synchronize(scope, false, cx);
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
        move |_, reply, cx| configured(scope, &configuration, reply, cx),
    );
    if accepted.is_some() {
        backend.applying_configuration = true;
    } else {
        end(scope, BackendFailure::Unavailable, cx);
    }
}

fn configured(
    scope: DashboardScope,
    configuration: &notifications::Configuration,
    reply: Message,
    cx: &mut App,
) {
    if matches!(reply, Message::Prompt(_)) {
        return;
    }
    let backend = &mut cx.global_mut::<Shell>().backend;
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
                notifications::activate(activate);
            }
            resume_dashboard(current, cx);
        }
        Message::Failure(error) if latest => end(current, error, cx),
        Message::Failure(_) => resume_dashboard(current, cx),
        Message::Prompt(_) => unreachable!(),
    }
}

pub fn stop(scope: DashboardScope, cx: &mut App) {
    if let Some(native) = native_scope(scope, cx) {
        let backend = &mut cx.global_mut::<Shell>().backend;
        backend.dashboard = None;
        backend.close(native);
    }
}

fn native_scope(scope: DashboardScope, cx: &App) -> Option<ScopeId> {
    cx.global::<Shell>()
        .backend
        .dashboard
        .as_ref()
        .filter(|feed| feed.portable == scope)
        .map(|feed| feed.native)
}

fn end(scope: DashboardScope, failure: BackendFailure, cx: &mut App) {
    if native_scope(scope, cx).is_none() && cx.global::<Shell>().backend.dashboard.is_some() {
        return;
    }
    match failure {
        BackendFailure::AuthenticationRequired => {
            stop_diagnostics(cx);
            dispatch(Event::BackendChanged(BackendStatus::SignedOut), cx);
        }
        BackendFailure::StaleReference | BackendFailure::Unavailable
            if native_scope(scope, cx).is_some() =>
        {
            dispatch(
                Event::BackendChanged(BackendStatus::Reconnecting(scope.authority)),
                cx,
            );
            schedule_restore(scope.authority, cx);
        }
        error => dispatch(
            Event::DashboardEnded {
                scope,
                failure: error,
            },
            cx,
        ),
    }
}

fn synchronize(scope: DashboardScope, wait: bool, cx: &mut App) {
    let Some(native) = native_scope(scope, cx) else {
        return;
    };
    let backend = &mut cx.global_mut::<Shell>().backend;
    let feed = backend.dashboard.as_mut().expect("current feed");
    if feed.synchronizing {
        return;
    }
    feed.synchronizing = true;
    let accepted = backend.submit(
        native,
        Some(scope.authority),
        json!({ "synchronize": { "wait": wait } }),
        move |_, message, cx| {
            if native_scope(scope, cx).is_none() {
                return;
            }
            if matches!(message, Message::Prompt(_)) {
                return;
            }
            cx.global_mut::<Shell>()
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
                                let feed = cx
                                    .global_mut::<Shell>()
                                    .backend
                                    .dashboard
                                    .as_mut()
                                    .expect("current feed");
                                feed.sequence += 1;
                                let sequence = feed.sequence;
                                dispatch(
                                    Event::DashboardUpdate {
                                        scope,
                                        sequence,
                                        snapshot,
                                    },
                                    cx,
                                );
                            }
                            Ok(None) => {
                                end(scope, BackendFailure::AuthenticationRequired, cx);
                                return;
                            }
                            Err(_) => {
                                dispatch(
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
                    synchronize(scope, true, cx);
                }
                Message::Failure(error) => end(scope, error, cx),
                Message::Prompt(_) => {}
            }
        },
    );
    if accepted.is_none() {
        cx.global_mut::<Shell>()
            .backend
            .dashboard
            .as_mut()
            .expect("current feed")
            .synchronizing = false;
        end(scope, BackendFailure::Unavailable, cx);
    }
}

pub fn refresh(id: RequestId, scope: DashboardScope, cx: &mut App) {
    let request =
        json!({ "refresh": { "_0": category_tag(scope.category), "afterMutation": false } });
    read(
        id,
        scope,
        request,
        move |reply, cx| {
            dispatch(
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
    id: RequestId,
    scope: DashboardScope,
    reference: DashboardReference,
    limit: u8,
    cx: &mut App,
) {
    let request = json!({ "dashboardChecks": { "reference": Uuid::from_bytes(reference.0), "limit": limit } });
    read(
        id,
        scope,
        request,
        move |reply, cx| {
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
            dispatch(Event::ChecksFinished { id, result }, cx);
        },
        cx,
    );
}

fn read(
    id: RequestId,
    scope: DashboardScope,
    request: Value,
    callback: impl Fn(Result<Value, BackendFailure>, &mut App) + Clone + 'static,
    cx: &mut App,
) {
    if let Some(native) = native_scope(scope, cx) {
        let consume = callback.clone();
        let backend = &mut cx.global_mut::<Shell>().backend;
        if let Some(request) = backend.submit(
            native,
            Some(scope.authority),
            request,
            move |_, reply, cx| {
                if let Message::Prompt(_) = reply {
                    return;
                }
                cx.global_mut::<Shell>().backend.reads.remove(&id.0);
                let result = match reply {
                    Message::Success(reply) => Ok(reply.reply),
                    Message::Failure(error) => Err(error),
                    Message::Prompt(_) => unreachable!(),
                };
                consume(result, cx);
            },
        ) {
            backend.reads.insert(id.0, request);
            return;
        }
    }
    callback(Err(BackendFailure::Unavailable), cx);
}

pub fn cancel(id: RequestId, cx: &mut App) {
    let backend = &mut cx.global_mut::<Shell>().backend;
    if let Some(request) = backend.reads.remove(&id.0) {
        backend.cancel(request);
    }
}
