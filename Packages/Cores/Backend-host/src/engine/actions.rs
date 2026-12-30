//! The Actions details of a check, and the log of its job.

use super::attempts::{api_headers, api_url};
use super::{Dashboard, Engine, HostEvent, HostScope, TransportError, backend_failure};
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

    /// One leg of a log: the API request, which answers with a redirect, or the download from
    /// the storage service. The token goes to the API only.
    pub(super) fn start_log(&mut self, scope: HostScope, event: HostEvent) {
        let (attempt, limit) = (event.token, event.value as usize);
        let token = self.token_in_use();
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
