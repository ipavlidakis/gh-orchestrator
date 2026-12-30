//! The writes of one pull request scope. The bridge owns the GitHub rules and knows whether a
//! POST was sent, so it answers for every write.

use super::attempts::{api_headers, api_url};
use super::viewer::failure;
use super::{Engine, HostEvent, HostScope};
use crate::transport::Request;
use crate::viewer::{Expected, writes};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

/// `GH_BRIDGE_VIEWER_WRITE`, its POST mark, and its response.
pub(super) const WRITE: u32 = 35;
const POST_STARTED: u32 = 36;
pub(super) const VIEWER_HTTP: u32 = 37;
/// `GH_BRIDGE_SUCCESS`.
const SUCCESS: u32 = 0;

impl Engine {
    pub(super) fn write_viewer(&mut self, ticket: u64, scope: u64, write: &Value, command: &Value) {
        let address = match self.viewer_address(scope) {
            Ok(address) => address,
            Err(reason) => return self.fail(ticket, reason),
        };
        if write["address"] != address.wire() {
            return self.fail(ticket, "expiredReference");
        }
        let id = command.as_str().and_then(|id| Uuid::parse_str(id).ok());
        let Some(command) = id else {
            return self.fail(ticket, "invalidMessage");
        };
        let (code, rest, acknowledged) = match writes::operation(&write["operation"]) {
            Ok(operation) => operation,
            Err(reason) => return self.fail(ticket, reason),
        };
        let binding = match self.bind(scope, &address) {
            Ok(binding) => binding,
            Err(reply) => return self.reply(ticket, Err(reply)),
        };
        let mut body = command.as_bytes().to_vec();
        body.extend(rest);
        let expected = Expected::ViewerWrite {
            command,
            acknowledged,
        };
        self.load_bound(ticket, scope, (WRITE, code), binding, &body, expected);
    }

    /// The one POST of a write. The bridge counts it as possibly done only after the mark, so
    /// the mark comes directly before the send.
    pub(super) fn start_viewer_write(&mut self, scope: HostScope, event: HostEvent) {
        let attempt = event.token;
        let token = self.token_in_use();
        let split = usize::try_from(event.value).ok();
        let request = split
            .and_then(|split| event.bytes.split_at_checked(split))
            .and_then(|(target, payload)| {
                let url = api_url(self.config.endpoint, std::str::from_utf8(target).ok()?)?;
                let mut headers = api_headers(token?);
                headers.push(("content-type", "application/json".to_owned()));
                Some(Request {
                    url,
                    headers,
                    body: Some(payload.to_vec()),
                    limit: 256 * 1024,
                    truncate: false,
                })
            })
            .filter(|_| self.has_worker())
            .filter(|_| self.apply(scope, POST_STARTED, 0, attempt, &[], &[]) == 0);
        let cancel = Arc::new(AtomicBool::new(false));
        if !self.send(scope.account, attempt, cancel, request) {
            self.attempts.remove(&attempt);
            self.apply(scope, VIEWER_HTTP, 0, attempt, &[], &[]);
        }
    }
}

/// The end of a write.
pub(super) fn outcome(
    event: &HostEvent,
    command: Uuid,
    acknowledged: bool,
) -> Result<Value, Value> {
    if event.code != SUCCESS {
        let write = writes::failure(event.code, command);
        return Err(write.unwrap_or_else(|| failure(event.code, event.value)));
    }
    // A success that the host cannot read was still sent, so it is not a plain failure.
    writes::written(acknowledged, &event.bytes)
        .map_err(|_| json!({"backend": {"_0": {"uncertain": {"command": command}}}}))
}
