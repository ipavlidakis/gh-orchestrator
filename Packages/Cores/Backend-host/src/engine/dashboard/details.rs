//! The lazy check details of one dashboard row. The bridge loads them, one read at a time.

use super::super::{HostEvent, backend_failure};
use super::{Engine, bridge_failure};
use crate::dashboard::{checks, checks_failure, checks_reply};
use serde_json::Value;
use uuid::Uuid;

const DASHBOARD_DETAILS: u32 = 18;
const CHECKS: u32 = 0;
/// The terminal code with a typed reason.
const FAILURE: u32 = 23;

impl Engine {
    pub(super) fn checks(&mut self, ticket: u64, scope: u64, payload: &Value) {
        let reference = payload["reference"].as_str().map(Uuid::parse_str);
        let (Some(Ok(handle)), Some(limit)) = (reference, payload["limit"].as_i64()) else {
            return self.fail(ticket, "invalidMessage");
        };
        if scope == 0 {
            return self.fail(ticket, "invalidMessage");
        }
        let row = self.feeds.get(&scope).and_then(|feed| feed.row(handle));
        let Some((reference, rollup)) = row else {
            return self.fail(ticket, "expiredReference");
        };
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        if session.dashboard.checking.is_some() {
            return self.fail(ticket, "capacityExceeded");
        }
        let body = match checks(session.dashboard.generation, &reference, &rollup, limit) {
            Ok(body) => body,
            Err(reason) => return self.fail(ticket, reason),
        };
        let physical = session.scope;
        self.next_request += 1;
        let token = self.next_request;
        session.dashboard.checking = Some((token, ticket));
        let status = self.apply(physical, DASHBOARD_DETAILS, CHECKS, token, &[], &body);
        if status != 0
            && let Some(session) = &mut self.session
            && session.dashboard.checking.take().is_some()
        {
            let reason = match status {
                3 => "capacityExceeded",
                _ => bridge_failure(status),
            };
            self.fail(ticket, reason);
        }
    }

    pub(super) fn checked(&mut self, event: &HostEvent) {
        let Some(session) = &mut self.session else {
            return;
        };
        let checking = session.dashboard.checking;
        let Some((_, ticket)) = checking.filter(|(token, _)| *token == event.token) else {
            return;
        };
        session.dashboard.checking = None;
        let authority = session.authority;
        let failure = match event.code {
            0 => match checks_reply(&event.bytes) {
                Ok(reply) => return self.reply(ticket, Ok((Some(authority), reply))),
                Err(reason) => backend_failure(reason),
            },
            FAILURE => checks_failure(event.value, &event.bytes),
            code => backend_failure(match code {
                3 => "signedOut",
                4 => "capacityExceeded",
                9 => "staleReference",
                10 => "expiredReference",
                _ => "unavailable",
            }),
        };
        self.reply(ticket, Err(failure));
    }
}
