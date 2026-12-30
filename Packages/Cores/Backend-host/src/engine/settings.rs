//! The settings reads of one repositories scope. The bridge loads them and owns their rules.

use super::{CANCEL, Engine, HostEvent, backend_failure, dashboard::bridge_failure};
use crate::dashboard::date;
use crate::settings::{reply, request};
use serde_json::{Value, json};

const SETTINGS_READ: u32 = 13;
/// `GH_BRIDGE_FULL`: the bridge takes a few reads at a time.
const FULL: u32 = 3;

impl Engine {
    pub(super) fn read_settings(&mut self, ticket: u64, scope: u64, read: &Value) {
        if self.feeds.get(&scope).is_none_or(|feed| !feed.repositories) {
            return self.fail(ticket, "invalidMessage");
        }
        let (body, feature) = match request(read) {
            Ok(request) => request,
            Err(reason) => return self.fail(ticket, reason),
        };
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        self.next_request += 1;
        let token = self.next_request;
        session.dashboard.reading.insert(token, (ticket, feature));
        let physical = session.scope;
        let status = self.apply(physical, SETTINGS_READ, 0, token, &[], &body);
        if status != 0
            && let Some(session) = &mut self.session
            && session.dashboard.reading.remove(&token).is_some()
        {
            self.fail(
                ticket,
                match status {
                    FULL => "capacityExceeded",
                    _ => bridge_failure(status),
                },
            );
        }
    }

    pub(super) fn cancel_settings(&mut self, ticket: u64) {
        let Some(session) = &mut self.session else {
            return;
        };
        let reading = session.dashboard.reading.iter();
        let token = reading.into_iter().find(|(_, read)| read.0 == ticket);
        let Some(token) = token.map(|(token, _)| *token) else {
            return;
        };
        session.dashboard.reading.remove(&token);
        let physical = session.scope;
        self.apply(physical, CANCEL, 0, token, &[], &[]);
        self.fail(ticket, "cancelled");
    }

    pub(super) fn settings_terminal(&mut self, event: &HostEvent) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some((ticket, feature)) = session.dashboard.reading.remove(&event.token) else {
            return;
        };
        let authority = session.authority;
        let failed = |reason: Value| json!({"backend": {"_0": {"settings": {"_0": {"feature": feature, "reason": reason}}}}});
        let status = |status| failed(json!({"requestStatus": {"_0": status}}));
        // `GH_BRIDGE_*` terminal codes, as `RustBackendRuntime` maps them.
        let failure = match event.code {
            0 => match reply(feature, &event.bytes) {
                Ok(value) => return self.reply(ticket, Ok((Some(authority), value))),
                Err(reason) => backend_failure(reason),
            },
            1 => backend_failure("cancelled"),
            2 => failed(json!({"unavailable": {}})),
            3 => backend_failure("signedOut"),
            4 => backend_failure("responseTooLarge"),
            code @ (5 | 6 | 11) => {
                let bucket = match code {
                    5 => "rest",
                    6 => "secondary",
                    _ => "graphQL",
                };
                let retry = date(event.value as f64 / 1000.);
                json!({"backend": {"_0": {"throttled": {"_0": {"bucket": bucket, "retryAt": retry}}}}})
            }
            7 => backend_failure("denied"),
            8 => failed(json!({"invalidResponse": {}})),
            9 => backend_failure("staleReference"),
            10 => backend_failure("expiredReference"),
            12 => failed(json!({"invalidRepository": {}})),
            13 => status(event.value),
            24 => match event.value {
                1 => failed(json!({"denied": {"_0": "oauthAppRestricted"}})),
                2 => failed(json!({"denied": {"_0": "samlRequired"}})),
                3 => failed(json!({"denied": {"_0": "ipNotAllowed"}})),
                _ => status(403),
            },
            _ => backend_failure("unavailable"),
        };
        self.reply(ticket, Err(failure));
    }
}
