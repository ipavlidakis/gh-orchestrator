//! The Actions details of a check, the log of its job, and the retries.

use super::attempts::{api_headers, api_url};
use super::{Dashboard, Engine, HostEvent, HostScope, TransportError, backend_failure};
use crate::dashboard::issued;
use crate::transport::{Request, Response};
use crate::viewer::{self, Expected};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

/// `GH_BRIDGE_ACTIONS_SUBMIT` and `GH_BRIDGE_ACTIONS_LOG`.
const ACTIONS: u32 = 15;
const LOG: u32 = 16;
const LOG_HTTP: u32 = 17;
/// `GH_BRIDGE_ACTIONS_WRITE`, its POST mark, and its reply.
const WRITE: u32 = 32;
const POST_STARTED: u32 = 33;
pub(super) const WRITE_HTTP: u32 = 34;
/// The write code that retires a generation.
const RETIRE_WRITES: u32 = 4;
/// `GH_BRIDGE_ACTIONS_WRITE_OUTCOME`.
const OUTCOME: u32 = 40;
/// The direct requests of a write: `GH_BRIDGE_ACTIONS_WRITE_ACCESS` and `_MUTATION`.
const ACCESS: u32 = 0;
const MUTATION: u32 = 3;
/// `GH_BRIDGE_ACTIONS_LOG_API`.
const API: u32 = 0;
/// `GH_BRIDGE_ACTIONS_LOG_HTTP_*`.
const HTTP_FAILURE: u32 = 0;
const HTTP_CANCELLED: u32 = 1;
const REJECTED_ROUTE: u32 = 2;
/// As the bridge and `RustBackendRuntime` bound the selections.
const SELECTIONS: usize = 256;

/// The selection that `RustBackendActionsWriteCodec` names for one details read, so that the
/// bridge knows it again in a retry.
pub(super) fn selection_id(runtime: u128, token: u64) -> Uuid {
    Uuid::from_u128(runtime ^ ((0x6768_5f61_6374_696f << 64) | u128::from(token)))
}

/// A details reply that a log command can name.
pub(super) struct Selected {
    id: Uuid,
    address: Value,
    /// The bridge's handle of the job's log.
    ticket: u64,
}

impl Dashboard {
    pub(super) fn selected(&mut self, id: Uuid, address: &Value, ticket: u64) {
        if self.selections.len() == SELECTIONS {
            self.selections.pop_front();
        }
        let address = address.clone();
        self.selections.push_back(Selected {
            id,
            address,
            ticket,
        });
    }

    fn ticket_of(&self, selection: &Value) -> Option<u64> {
        let id = Uuid::parse_str(selection["id"].as_str()?).ok()?;
        self.selections
            .iter()
            .find(|issued| issued.id == id && issued.address == selection["address"])
            .map(|issued| issued.ticket)
    }
}

impl Engine {
    /// `details` of a check, or `jobLog` of the details that this session read. A details
    /// reference came from a checks read of a viewer scope, or from the listing of a
    /// dashboard scope.
    pub(super) fn read_actions(&mut self, ticket: u64, scope: u64, read: &Value) {
        let Some(feed) = self.feeds.get(&scope) else {
            return self.fail(ticket, "expiredReference");
        };
        let Some(session) = &self.session else {
            return self.fail(ticket, "signedOut");
        };
        let confirm = &read["confirmRetry"];
        if confirm.is_object() {
            return self.retry(ticket, scope, confirm, false, true);
        }
        let mut body = session.dashboard.viewer_generation();
        if read["jobLog"].is_object() {
            let Some(handle) = session.dashboard.ticket_of(&read["jobLog"]["_0"]) else {
                return self.fail(ticket, "expiredReference");
            };
            body.extend(handle.to_be_bytes());
            return self.load(ticket, scope, (LOG, 0), &body, Expected::JobLog);
        }
        let listed = |reference: &Value| feed.lists(reference);
        let request = viewer::actions::request(feed.viewer.as_ref(), listed, read);
        let (code, rest, address) = match request {
            Ok(request) => request,
            Err(reason) => return self.fail(ticket, reason),
        };
        body.extend(rest);
        self.load(
            ticket,
            scope,
            (ACTIONS, code),
            &body,
            Expected::Actions(address),
        );
    }

    /// `rerunJob` of a dashboard check, or `rerunFailedJobs` of the details that this session
    /// read.
    pub(super) fn write_actions(&mut self, ticket: u64, scope: u64, write: &Value) {
        let dashboard = &write["dashboard"]["_0"]["rerunJob"];
        let failed = &write["actionsFeature"]["_0"]["rerunFailedJobs"];
        match (dashboard.is_object(), failed.is_object()) {
            (true, _) => self.retry(ticket, scope, dashboard, true, false),
            (_, true) => self.retry(ticket, scope, failed, false, false),
            // ponytail: the viewer writes join with their slice.
            _ => self.fail(ticket, "unavailable"),
        }
    }

    /// A retry, or with `confirm` the check whether one that ended as uncertain happened.
    pub(super) fn retry(
        &mut self,
        ticket: u64,
        scope: u64,
        fields: &Value,
        dashboard: bool,
        confirm: bool,
    ) {
        let Some(session) = &self.session else {
            return self.fail(ticket, "signedOut");
        };
        let mut body = session.dashboard.viewer_generation();
        let feed = self.feeds.get(&scope);
        let command = match write_input(&mut body, fields, dashboard, |reference| {
            feed.is_some_and(|feed| feed.lists(reference))
        }) {
            Ok(command) => command,
            Err(reason) => return self.fail(ticket, reason),
        };
        let code = u32::from(!dashboard) + 2 * u32::from(confirm);
        let expected = Expected::Write {
            command,
            dashboard,
            confirm,
        };
        self.load(ticket, scope, (WRITE, code), &body, expected);
    }

    /// The bridge stops the writes of an earlier dashboard generation.
    pub(super) fn retire_writes(&mut self, (configuration, epoch): (Uuid, u64)) {
        let Some(physical) = self.session.as_ref().map(|session| session.scope) else {
            return;
        };
        let mut body = configuration.as_bytes().to_vec();
        body.extend(epoch.to_be_bytes());
        self.apply(physical, WRITE, RETIRE_WRITES, 0, &[], &body);
    }

    /// One direct request of a write. The bridge counts a mutation as possibly done only after
    /// the mark, so the mark comes directly before the send.
    pub(super) fn start_write(&mut self, scope: HostScope, event: HostEvent) {
        let attempt = event.token;
        let token = self.token_in_use();
        let split = usize::try_from(event.value).ok();
        let request = split
            .and_then(|split| event.bytes.split_at_checked(split))
            .and_then(|(target, payload)| {
                let url = api_url(self.config.endpoint, std::str::from_utf8(target).ok()?)?;
                let mut headers = api_headers(token?);
                if event.code == ACCESS {
                    headers.push(("content-type", "application/json".to_owned()));
                }
                let posts = event.code == ACCESS || event.code == MUTATION;
                Some(Request {
                    url,
                    headers,
                    body: posts.then(|| payload.to_vec()),
                    limit: 256 * 1024,
                    truncate: false,
                })
            })
            .filter(|_| self.has_worker())
            .filter(|_| {
                event.code != MUTATION || self.apply(scope, POST_STARTED, 0, attempt, &[], &[]) == 0
            });
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.send(scope.account, attempt, cancel, request) {
            self.attempts.remove(&attempt);
            self.apply(scope, WRITE_HTTP, HTTP_FAILURE, attempt, &[], &[]);
        }
    }

    /// One leg of a log: the API request, which answers with a redirect, or the download from
    /// the storage service. The token goes to the API only.
    pub(super) fn start_log(&mut self, scope: HostScope, event: HostEvent) {
        let (attempt, limit) = (event.token, event.value as usize);
        let token = self.token_in_use();
        if event.code == API && token.is_none() {
            return self.end_session();
        }
        let request = std::str::from_utf8(&event.bytes).ok().and_then(|target| {
            let (url, headers) = match event.code {
                API => (api_url(self.config.endpoint, target)?, api_headers(token?)),
                _ => {
                    let identity = ("accept-encoding", "identity".to_owned());
                    (target.to_owned(), vec![identity])
                }
            };
            Some(Request {
                url,
                headers,
                body: None,
                limit,
                truncate: true,
            })
        });
        let failure = match request {
            Some(_) => HTTP_FAILURE,
            None => REJECTED_ROUTE,
        };
        self.log_legs.insert(attempt, limit);
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.send(scope.account, attempt, cancel, request) {
            self.attempts.remove(&attempt);
            self.log_legs.remove(&attempt);
            self.apply(scope, LOG_HTTP, failure, attempt, &[], &[]);
        }
    }

    pub(super) fn log_response(
        &mut self,
        scope: HostScope,
        attempt: u64,
        limit: usize,
        result: Result<Response, TransportError>,
    ) {
        let (code, headers, body) = match result {
            Ok(mut response) => {
                let truncated = response.body.len() > limit;
                response.body.truncate(limit);
                let headers = log_headers(truncated, &response.headers);
                (u32::from(response.status), headers, response.body)
            }
            Err(TransportError::Cancelled) => (HTTP_CANCELLED, Vec::new(), Vec::new()),
            Err(_) => (HTTP_FAILURE, Vec::new(), Vec::new()),
        };
        if self.apply(scope, LOG_HTTP, code, attempt, &headers, &body) != 0 {
            self.apply(scope, LOG_HTTP, HTTP_FAILURE, attempt, &[], &[]);
        }
    }
}

/// The write input after the generation, and its command ID.
fn write_input(
    body: &mut Vec<u8>,
    fields: &Value,
    dashboard: bool,
    listed: impl Fn(&Value) -> bool,
) -> Result<Uuid, &'static str> {
    const INVALID: &str = "invalidMessage";
    let id = |value: &Value| {
        let text = value.as_str().ok_or(INVALID)?;
        Uuid::parse_str(text).map_err(|_| INVALID)
    };
    let command = id(&fields["command"])?;
    body.extend(command.as_bytes());
    if dashboard {
        let reference = &fields["_0"];
        if !listed(reference) {
            return Err("expiredReference");
        }
        body.extend(issued(reference)?);
        for name in ["runID", "jobID"] {
            body.extend(fields[name].as_i64().ok_or(INVALID)?.to_be_bytes());
        }
    } else {
        let (selection, address) = (&fields["_0"], &fields["_0"]["address"]);
        body.extend(id(&selection["id"])?.as_bytes());
        for name in ["owner", "repository"] {
            let text = address[name].as_str().ok_or(INVALID)?;
            let length = u16::try_from(text.len()).map_err(|_| "capacityExceeded")?;
            body.extend(length.to_be_bytes());
            body.extend(text.as_bytes());
        }
        body.extend(address["number"].as_i64().ok_or(INVALID)?.to_be_bytes());
    }
    Ok(command)
}

/// The end of a write, as `RustBackendActionsWriteCodec` reads it.
pub(super) fn write_reply(
    event: &HostEvent,
    command: Uuid,
    dashboard: bool,
    confirm: bool,
) -> Result<Value, Value> {
    if event.code != OUTCOME {
        return Err(actions_failure(event.code, event.value));
    }
    let feature = if dashboard {
        "dashboard"
    } else {
        "actionsFeature"
    };
    match event.value {
        0 if !confirm => Ok(json!({"written": {"_0": {feature: {"_0": {"rerunAccepted": {}}}}}})),
        1 | 2 if confirm => {
            let confirmed = json!({"_0": event.value == 2});
            Ok(json!({"read": {"_0": {feature: {"_0": {"retryConfirmed": confirmed}}}}}))
        }
        value => Err(write_failure(value, &event.bytes, command, dashboard)),
    }
}

fn write_failure(value: u64, bytes: &[u8], command: Uuid, dashboard: bool) -> Value {
    let actions = |reason: Value| json!({"backend": {"_0": {"actions": {"_0": reason}}}});
    let diagnostics = |name: &str| actions(json!({"diagnostics": {"_0": {name: {}}}}));
    let board = |reason: Value| json!({"backend": {"_0": {"dashboard": {"_0": reason}}}});
    let detail = |name: &str| board(json!({"detail": {"_0": {name: {}}}}));
    let status = <[u8; 2]>::try_from(bytes).map(u16::from_be_bytes).ok();
    match (value.wrapping_sub(256), status) {
        (14, Some(status)) if dashboard => board(json!({"jobRetryStatus": {"_0": status}})),
        (17, Some(status)) if dashboard => board(json!({"requestStatus": {"_0": status}})),
        (14 | 17, Some(status)) => actions(json!({"requestStatus": {"_0": status}})),
        (2, _) => backend_failure("alreadySubmitted"),
        (3, _) => backend_failure("capacityExceeded"),
        (4, _) => diagnostics("retryInProgress"),
        (5, _) => backend_failure("expiredReference"),
        (6, _) => detail("changedSession"),
        (7, _) => backend_failure("cancelled"),
        (8, _) => diagnostics("unsupportedCheck"),
        (9, _) => detail("changedHead"),
        (10, _) => diagnostics("runChanged"),
        (11, _) => diagnostics("retryLimitReached"),
        (12, _) => diagnostics("retryNotPermitted"),
        (13, _) => backend_failure("signedOut"),
        (15, _) => json!({"backend": {"_0": {"uncertain": {"command": command}}}}),
        (16, _) => backend_failure("staleReference"),
        (18, _) => actions(json!({"unavailable": {}})),
        _ => backend_failure("invalidMessage"),
    }
}

/// The truncation flag, the redirect location and the MIME type, as the bridge reads them.
fn log_headers(truncated: bool, headers: &str) -> Vec<u8> {
    let value = |name: &str| {
        let mut lines = headers.lines().filter_map(|line| line.split_once(':'));
        lines.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    let kind = value("content-type").map(|kind| kind.split(';').next().unwrap_or(kind).trim());
    let mut bytes = vec![u8::from(truncated)];
    for text in [value("location"), kind] {
        match text.and_then(|text| Some((u16::try_from(text.len()).ok()?, text))) {
            Some((length, text)) => {
                bytes.push(1);
                bytes.extend(length.to_be_bytes());
                bytes.extend(text.as_bytes());
            }
            None => bytes.push(0),
        }
    }
    bytes
}

/// `GH_BRIDGE_*` terminal codes of an Actions read, as `RustBackendRuntime` maps them.
pub(super) fn actions_failure(code: u32, value: u64) -> Value {
    let actions = |reason: Value| json!({"backend": {"_0": {"actions": {"_0": reason}}}});
    let diagnostics = |name: &str| actions(json!({"diagnostics": {"_0": {name: {}}}}));
    match code {
        1 => backend_failure("cancelled"),
        2 => actions(json!({"unavailable": {}})),
        3 => backend_failure("signedOut"),
        4 => backend_failure("responseTooLarge"),
        7 => backend_failure("denied"),
        8 => backend_failure("invalidMessage"),
        9 => backend_failure("staleReference"),
        10 => backend_failure("expiredReference"),
        5 | 6 | 11 => {
            let bucket = match code {
                5 => "rest",
                6 => "secondary",
                _ => "graphQL",
            };
            let retry = crate::dashboard::date(value as f64 / 1000.);
            json!({"backend": {"_0": {"throttled": {"_0": {"bucket": bucket, "retryAt": retry}}}}})
        }
        18 => diagnostics("unsupportedCheck"),
        19 => actions(json!({"requestStatus": {"_0": value}})),
        20 => {
            json!({"backend": {"_0": {"dashboard": {"_0": {"detail": {"_0": {"changedHead": {}}}}}}}})
        }
        22 => diagnostics(match value {
            0 => "logAccessDenied",
            1 => "logExpired",
            2 => "logRedirectRejected",
            3 => "logUnavailable",
            _ => "logRequestFailed",
        }),
        _ => backend_failure("unavailable"),
    }
}
