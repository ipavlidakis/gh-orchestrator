use crate::{Shell, dispatch, platform, wire};
use gh_rust_frontend::{
    dashboard::{Authority, BackendFailure, DashboardReference, DashboardScope, RequestId},
    frontend::{BackendStatus, Event},
    settings::{Category, NotificationTrigger},
};
use gpui::App;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, ffi::c_void, time::Duration};
use uuid::Uuid;

#[allow(dead_code)] // The shared ABI also declares statuses consumed by other native callers.
#[path = "../../../Sources/Backend/RustFrontendBridge/frontend_backend.rs"]
mod abi;
use abi::{Host, ROOT_SCOPE, Request, Scope};

pub struct Backend {
    host: Host,
    configured: bool,
    serial: u64,
    auth: Option<(Request, Auth)>,
    reads: BTreeMap<u64, Request>,
    dashboard: Option<Feed>,
    applying_configuration: bool,
    diagnostics: Option<Scope>,
    notification_scope: Uuid,
}

struct Feed {
    portable: DashboardScope,
    native: Scope,
    sequence: u64,
    configuration: Option<Value>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Auth {
    Restore,
    SignIn,
    Cancelling,
    SignOut,
}

enum Message {
    Prompt(Value),
    Success(Success),
    Failure(BackendFailure),
}

#[derive(Deserialize)]
struct Success {
    authority: Option<Uuid>,
    reply: Value,
}

type Completion = Box<dyn Fn(Request, Message, &mut App)>;

impl Backend {
    pub fn new(host: u64, configured: bool) -> Self {
        Self {
            host: Host(host),
            configured,
            serial: 0,
            auth: None,
            reads: BTreeMap::new(),
            dashboard: None,
            applying_configuration: false,
            diagnostics: None,
            notification_scope: Uuid::new_v4(),
        }
    }

    fn open(&self, value: Value) -> Option<Scope> {
        let wire = value.to_string();
        let mut scope = ROOT_SCOPE;
        let status = unsafe {
            abi::gh_frontend_backend_v1_open(self.host, wire.as_ptr(), wire.len(), &mut scope)
        };
        (status == abi::ACCEPTED).then_some(scope)
    }

    fn submit(
        &mut self,
        scope: Scope,
        authority: Option<Authority>,
        command: Value,
        completion: impl Fn(Request, Message, &mut App) + 'static,
    ) -> Option<Request> {
        self.serial = self.serial.checked_add(1)?;
        let request = Request(self.serial);
        let wire = json!({
            "authority": authority.map(|authority| Uuid::from_bytes(authority.0)),
            "request": command
        })
        .to_string();
        let context = Box::into_raw(Box::new(Box::new(completion) as Completion));
        let result = unsafe {
            abi::gh_frontend_backend_v1_submit(
                self.host,
                scope,
                request,
                wire.as_ptr(),
                wire.len(),
                context.cast(),
                Some(receive),
            )
        };
        if result == abi::ACCEPTED {
            Some(request)
        } else {
            // The native ABI promises it never invokes a rejected request's callback.
            drop(unsafe { Box::from_raw(context) });
            None
        }
    }

    fn cancel(&self, request: Request) {
        unsafe { abi::gh_frontend_backend_v1_cancel(self.host, request) };
    }

    fn close(&self, scope: Scope) {
        unsafe { abi::gh_frontend_backend_v1_close(self.host, scope) };
    }

    pub fn shutdown(&self) {
        unsafe { abi::gh_frontend_backend_v1_shutdown(self.host) };
    }
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    id: Request,
    kind: u32,
    bytes: *const u8,
    count: usize,
) {
    // The host gives Rust one valid byte buffer for the callback duration and one terminal callback.
    let bytes = unsafe { std::slice::from_raw_parts(bytes, count) };
    let context = context.cast::<Completion>();
    if kind == abi::DEVICE_PROMPT {
        if let Ok(prompt) = serde_json::from_slice(bytes) {
            platform::update(|cx| unsafe { (&*context)(id, Message::Prompt(prompt), cx) });
        }
        return;
    }
    let callback = unsafe { Box::from_raw(context) };
    let message = match kind {
        abi::SUCCESS => serde_json::from_slice(bytes).map(Message::Success),
        abi::FAILURE => {
            serde_json::from_slice(bytes).map(|value| Message::Failure(wire::failure(&value)))
        }
        _ => Ok(Message::Failure(BackendFailure::Unavailable)),
    };
    let message = message.unwrap_or(Message::Failure(BackendFailure::Unavailable));
    platform::update(|cx| callback(id, message, cx));
}

pub fn start(cx: &mut App) {
    if cx.global::<Shell>().backend.configured {
        session(Auth::Restore, cx);
    } else {
        dispatch(Event::BackendChanged(BackendStatus::NotConfigured), cx);
    }
}

pub fn sign_in(cx: &mut App) {
    let backend = &cx.global::<Shell>().backend;
    if backend.configured && backend.auth.is_none() {
        dispatch(
            Event::BackendChanged(BackendStatus::Authorizing {
                user_code: String::new(),
                verification_url: String::new(),
            }),
            cx,
        );
        session(Auth::SignIn, cx);
    }
}

pub fn cancel_sign_in(cx: &mut App) {
    let backend = &mut cx.global_mut::<Shell>().backend;
    if let Some((id, Auth::SignIn)) = backend.auth {
        backend.cancel(id);
        backend.auth = Some((id, Auth::Cancelling));
    }
}

pub fn sign_out(cx: &mut App) {
    if cx.global::<Shell>().backend.auth.is_none() {
        session(Auth::SignOut, cx);
    }
}

fn session(action: Auth, cx: &mut App) {
    let tag = match action {
        Auth::Restore => "status",
        Auth::SignIn => "authorize",
        Auth::SignOut => "signOut",
        Auth::Cancelling => return,
    };
    let backend = &mut cx.global_mut::<Shell>().backend;
    backend.auth = backend
        .submit(ROOT_SCOPE, None, json!({ tag: {} }), session_message)
        .map(|request| (request, action));
    if backend.auth.is_none() {
        dispatch(
            Event::BackendChanged(BackendStatus::Failed(BackendFailure::Unavailable)),
            cx,
        );
    }
}

fn session_message(id: Request, message: Message, cx: &mut App) {
    let Some((current, action)) = cx.global::<Shell>().backend.auth else {
        return;
    };
    if id != current {
        return;
    }
    if let Message::Prompt(prompt) = message {
        if action == Auth::SignIn
            && let (Some(code), Some(url)) =
                (prompt["code"].as_str(), prompt["verificationURL"].as_str())
        {
            dispatch(
                Event::BackendChanged(BackendStatus::Authorizing {
                    user_code: code.to_owned(),
                    verification_url: url.to_owned(),
                }),
                cx,
            );
            platform::open_url(url);
        }
        return;
    }

    let shell = cx.global_mut::<Shell>();
    shell.backend.auth = None;
    let previous = shell.frontend.backend_status().clone();
    let status = match message {
        Message::Success(success) if action == Auth::Restore => {
            let Some(authority) = success.authority else {
                dispatch(
                    Event::BackendChanged(BackendStatus::Failed(BackendFailure::Unavailable)),
                    cx,
                );
                return;
            };
            shell.account = success
                .reply
                .pointer("/ready/account")
                .and_then(Value::as_str)
                .map(str::to_owned);
            BackendStatus::Ready(Authority(authority.into_bytes()))
        }
        Message::Success(_) if action == Auth::SignOut => BackendStatus::SignedOut,
        Message::Success(_) => {
            // A cancellation can race the trusted store's publication receipt. Re-read the
            // verified session and display what actually committed.
            session(Auth::Restore, cx);
            return;
        }
        Message::Failure(BackendFailure::AuthenticationRequired | BackendFailure::Cancelled) => {
            BackendStatus::SignedOut
        }
        Message::Failure(error) => {
            if action == Auth::Restore
                && let BackendStatus::Reconnecting(authority) = previous
                && matches!(
                    error,
                    BackendFailure::Unavailable | BackendFailure::StaleReference
                )
            {
                schedule_restore(authority, cx);
                return;
            }
            BackendStatus::Failed(error)
        }
        Message::Prompt(_) => unreachable!(),
    };
    let quiet_scope = match (&previous, &status) {
        (BackendStatus::Reconnecting(old), BackendStatus::Ready(new)) if old == new => {
            shell.backend.dashboard.as_ref().map(|feed| feed.portable)
        }
        _ => None,
    };
    if !matches!(status, BackendStatus::Ready(_)) {
        shell.account = None;
    }
    dispatch(Event::BackendChanged(status), cx);
    if let Some(scope) = quiet_scope {
        resume_dashboard(scope, cx);
    }
    if matches!(
        cx.global::<Shell>().frontend.backend_status(),
        BackendStatus::Ready(_)
    ) {
        watch_diagnostics(cx);
    } else {
        stop_diagnostics(cx);
    }
}

fn schedule_restore(authority: Authority, cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(Duration::from_secs(2)).await;
        cx.update(|cx| {
            let shell = cx.global::<Shell>();
            if shell.backend.auth.is_none()
                && shell.frontend.backend_status() == &BackendStatus::Reconnecting(authority)
            {
                session(Auth::Restore, cx);
            }
        });
    })
    .detach();
}

fn category(category: Category) -> &'static str {
    match category {
        Category::Authored => "authored",
        Category::ReviewRequested => "reviewRequested",
    }
}

pub fn watch(scope: DashboardScope, search_limit: u8, polling_seconds: u16, cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let category = category(scope.category);
    let Some(native) = shell
        .backend
        .open(json!({ "dashboard": { "_0": category } }))
    else {
        end(scope, BackendFailure::Unavailable, cx);
        return;
    };
    let settings = shell.frontend.settings();
    let repositories: Vec<_> = settings
        .repositories
        .iter()
        .map(|repo| {
            json!({
                "owner": repo.owner(), "name": repo.name()
            })
        })
        .collect();
    let rules: Vec<_> = settings.notification_rules.iter().map(|rule| {
        let triggers: Vec<_> = rule.triggers.iter().map(|trigger| match trigger {
            NotificationTrigger::PullRequestCreated => "pullRequestCreated",
            NotificationTrigger::Approval => "approval",
            NotificationTrigger::ChangesRequested => "changesRequested",
            NotificationTrigger::NewUnresolvedReviewComment => "newUnresolvedReviewComment",
            NotificationTrigger::WorkflowRunCompleted => "workflowRunCompleted",
            NotificationTrigger::WorkflowJobCompleted => "workflowJobCompleted",
        }).collect();
        json!({
            "repositoryID": rule.repository_id, "enabled": rule.enabled, "enabledTriggers": triggers,
            "workflowNameFilters": rule.workflows, "workflowJobNameFiltersByWorkflowName": rule.jobs_by_workflow
        })
    }).collect();
    let configure = json!({
        "configure": { "_0": {
            "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(),
            "notificationScope": shell.backend.notification_scope, "retiredNotificationScopes": [],
            "configuration": {
                "category": category, "repositories": repositories, "notifications": rules,
                "pageSize": search_limit, "interval": polling_seconds
            }
        }}
    });
    shell.backend.dashboard = Some(Feed {
        portable: scope,
        native,
        sequence: 0,
        configuration: Some(configure),
    });
    resume_dashboard(scope, cx);
}

fn resume_dashboard(scope: DashboardScope, cx: &mut App) {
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
        ROOT_SCOPE,
        Some(scope.authority),
        configuration,
        move |_, reply, cx| configured(scope, reply, cx),
    );
    if accepted.is_some() {
        backend.applying_configuration = true;
    } else {
        end(scope, BackendFailure::Unavailable, cx);
    }
}

fn configured(scope: DashboardScope, reply: Message, cx: &mut App) {
    if matches!(reply, Message::Prompt(_)) {
        return;
    }
    let backend = &mut cx.global_mut::<Shell>().backend;
    backend.applying_configuration = false;
    let Some(feed) = &mut backend.dashboard else {
        return;
    };
    let current = feed.portable;
    if scope != current {
        resume_dashboard(current, cx);
        return;
    }
    match reply {
        Message::Success(_) => {
            feed.configuration = None;
            synchronize(scope, false, cx);
        }
        Message::Failure(error) => end(scope, error, cx),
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

fn native_scope(scope: DashboardScope, cx: &App) -> Option<Scope> {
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
    let accepted = cx.global_mut::<Shell>().backend.submit(
        native,
        Some(scope.authority),
        json!({ "synchronize": { "wait": wait } }),
        move |_, message, cx| {
            if native_scope(scope, cx).is_none() {
                return;
            }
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
        end(scope, BackendFailure::Unavailable, cx);
    }
}

pub fn refresh(id: RequestId, scope: DashboardScope, cx: &mut App) {
    let request = json!({ "refresh": { "_0": category(scope.category), "afterMutation": false } });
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

fn malformed() -> BackendFailure {
    BackendFailure::Request {
        status: None,
        message: "The service returned unreadable data. Refresh to retry.".into(),
    }
}

pub fn watch_diagnostics(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    let BackendStatus::Ready(authority) = *shell.frontend.backend_status() else {
        return;
    };
    if shell.backend.diagnostics.is_some() {
        return;
    }
    if let Some(scope) = shell.backend.open(json!({ "diagnostics": {} })) {
        shell.backend.diagnostics = Some(scope);
        sync_diagnostics(scope, authority, false, cx);
    }
}

fn sync_diagnostics(scope: Scope, authority: Authority, wait: bool, cx: &mut App) {
    let accepted = cx.global_mut::<Shell>().backend.submit(
        scope,
        Some(authority),
        json!({ "synchronize": { "wait": wait } }),
        move |_, reply, cx| {
            let shell = cx.global_mut::<Shell>();
            if shell.backend.diagnostics != Some(scope) {
                return;
            }
            match reply {
                Message::Success(reply) => {
                    if let Some(records) = reply.reply.pointer("/feed/_0/snapshot/diagnostics/_0")
                        && let Ok(records) = serde_json::from_value(records.clone())
                    {
                        shell.diagnostics = records;
                        cx.refresh_windows();
                    }
                    sync_diagnostics(scope, authority, true, cx);
                }
                Message::Failure(_) => stop_diagnostics(cx),
                Message::Prompt(_) => {}
            }
        },
    );
    if accepted.is_none() {
        stop_diagnostics(cx);
    }
}

fn stop_diagnostics(cx: &mut App) {
    let shell = cx.global_mut::<Shell>();
    if let Some(scope) = shell.backend.diagnostics.take() {
        shell.backend.close(scope);
    }
    shell.diagnostics.clear();
}

/// Only the shell's allocator submits ABI requests. Each viewer keeps its own
/// scope and completion tickets, independent of dashboard request bookkeeping.
#[derive(Clone, Copy)]
pub struct ViewerScope(Scope);

pub fn open_viewer(address: Value, cx: &App) -> Option<ViewerScope> {
    cx.global::<Shell>()
        .backend
        .open(json!({"pullRequest":{"_0":address}}))
        .map(ViewerScope)
}

pub fn close_viewer(scope: ViewerScope, cx: &App) {
    cx.global::<Shell>().backend.close(scope.0);
}

pub fn read_viewer(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    expected: &'static str,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
        scope,
        authority,
        command,
        move |reply| {
            reply
                .pointer("/read/_0/viewer/_0")?
                .get(expected)?
                .get("_0")
        },
        completion,
        cx,
    )
}

pub fn read_viewer_actions(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    read_viewer_payload(
        scope,
        authority,
        command,
        |reply| reply.pointer("/read/_0/actionsFeature/_0/details"),
        completion,
        cx,
    )
}

fn read_viewer_payload(
    scope: &ViewerScope,
    authority: Authority,
    command: Value,
    extract: impl Fn(&Value) -> Option<&Value> + 'static,
    completion: impl Fn(Result<Value, BackendFailure>, &mut App) + 'static,
    cx: &mut App,
) -> bool {
    cx.global_mut::<Shell>()
        .backend
        .submit(scope.0, Some(authority), command, move |_, message, cx| {
            let reply = match message {
                Message::Success(success)
                    if success.authority == Some(Uuid::from_bytes(authority.0)) =>
                {
                    extract(&success.reply)
                        .cloned()
                        .ok_or(BackendFailure::Unavailable)
                }
                Message::Success(_) => Err(BackendFailure::StaleReference),
                Message::Failure(error) => Err(error),
                Message::Prompt(_) => return,
            };
            completion(reply, cx);
        })
        .is_some()
}
