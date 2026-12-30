//! The reads of one pull request scope. The host binds the scope on its first read; the bridge
//! owns the GitHub rules. Only GitHub mode can bind by address.

use super::{CANCEL, Dashboard, Engine, HostEvent, backend_failure, dashboard::bridge_failure};
use crate::Endpoint;
use crate::viewer::{self, Address, Expected, PatchKey, Request, shape::Issuer};
use serde_json::{Value, json};
use uuid::Uuid;

// `GH_BRIDGE_VIEWER_*`.
const VIEWER: u32 = 14;
const CLEAR: u32 = 3;
const BIND_ADDRESS: u32 = 13;
/// `GH_BRIDGE_ACTIONS_SUBMIT`.
const ACTIONS: u32 = 15;
/// `GH_BRIDGE_FULL`.
const FULL: u32 = 3;

/// One read that the bridge is loading.
pub(super) struct Viewing {
    pub(super) ticket: u64,
    scope: u64,
    reply: Expected,
}

impl Dashboard {
    pub(super) fn generation(&self) -> (Uuid, u64) {
        self.generation
    }

    /// The generation input of the bridge's viewer commands.
    pub(super) fn viewer_generation(&self) -> Vec<u8> {
        let (configuration, epoch) = self.generation;
        let mut bytes = configuration.as_bytes().to_vec();
        bytes.extend(epoch.to_be_bytes());
        bytes
    }
}

impl Engine {
    /// The pull request of a viewer scope.
    fn viewer_address(&self, scope: u64) -> Result<Address, &'static str> {
        let feed = self.feeds.get(&scope).ok_or("expiredReference")?;
        feed.viewer.clone().ok_or("invalidMessage")
    }

    pub(super) fn read_viewer(&mut self, ticket: u64, scope: u64, read: &Value) {
        let address = match self.viewer_address(scope) {
            Ok(address) => address,
            Err(reason) => return self.fail(ticket, reason),
        };
        let (code, rest, expected) = match viewer::request(&address, read) {
            Ok(Request::Read(code, rest, expected)) => (code, rest, expected),
            Ok(Request::Chunk(key, offset)) => return self.next_chunk(ticket, scope, key, offset),
            Err(reason) => return self.fail(ticket, reason),
        };
        let binding = match self.bind(scope, &address) {
            Ok(binding) => binding,
            Err(reply) => return self.reply(ticket, Err(reply)),
        };
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        let mut body = binding.to_be_bytes().to_vec();
        body.extend(session.dashboard.viewer_generation());
        body.extend(rest);
        self.load(ticket, scope, (VIEWER, code), &body, expected);
    }

    /// The details of a check. Its reference came from a checks read of a viewer scope, or
    /// from the listing of a dashboard scope.
    pub(super) fn read_actions(&mut self, ticket: u64, scope: u64, read: &Value) {
        let Some(feed) = self.feeds.get(&scope) else {
            return self.fail(ticket, "expiredReference");
        };
        let listed = |reference: &Value| feed.lists(reference);
        let request = viewer::actions::request(feed.viewer.as_ref(), listed, read);
        let (code, rest, address) = match request {
            Ok(request) => request,
            Err(reason) => return self.fail(ticket, reason),
        };
        let Some(session) = &self.session else {
            return self.fail(ticket, "signedOut");
        };
        let mut body = session.dashboard.viewer_generation();
        body.extend(rest);
        let expected = Expected::Actions(address);
        self.load(ticket, scope, (ACTIONS, code), &body, expected);
    }

    fn load(
        &mut self,
        ticket: u64,
        scope: u64,
        (tag, code): (u32, u32),
        body: &[u8],
        expected: Expected,
    ) {
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        self.next_request += 1;
        let token = self.next_request;
        let reading = Viewing {
            ticket,
            scope,
            reply: expected,
        };
        session.dashboard.viewing.insert(token, reading);
        let physical = session.scope;
        let status = self.apply(physical, tag, code, token, &[], body);
        if status != 0
            && let Some(session) = &mut self.session
            && session.dashboard.viewing.remove(&token).is_some()
        {
            self.fail(ticket, refusal(status));
        }
    }

    /// The bridge viewer of this scope. It needs no network.
    fn bind(&mut self, scope: u64, address: &Address) -> Result<u64, Value> {
        if self.config.endpoint != Endpoint::GitHub {
            return Err(backend_failure("unavailable"));
        }
        if let Some(binding) = self.feeds.get(&scope).and_then(|feed| feed.binding) {
            return Ok(binding);
        }
        let Some(session) = &self.session else {
            return Err(backend_failure("signedOut"));
        };
        let (physical, mut body) = (session.scope, session.dashboard.viewer_generation());
        body.extend(address.bytes().map_err(backend_failure)?);
        self.next_request += 1;
        let binding = self.next_request;
        self.binding = Some((binding, None));
        let status = self.apply(physical, VIEWER, BIND_ADDRESS, binding, &[], &body);
        let answer = self.binding.take().and_then(|(_, answer)| answer);
        match (status, answer) {
            (0, Some(0)) => {
                if let Some(feed) = self.feeds.get_mut(&scope) {
                    feed.binding = Some(binding);
                }
                Ok(binding)
            }
            (0, _) => Err(backend_failure("unavailable")),
            _ => Err(backend_failure(refusal(status))),
        }
    }

    /// Releases the bridge viewer of a closed scope.
    pub(super) fn unbind(&mut self, binding: u64) {
        if let Some(session) = &self.session {
            let physical = session.scope;
            self.apply(physical, VIEWER, CLEAR, 0, &[], &binding.to_be_bytes());
        }
    }

    /// The bridge retires a viewer of an earlier generation, so each scope binds again on its
    /// next read. The Swift host clears its bindings the same way.
    pub(super) fn unbind_viewers(&mut self) {
        let bound: Vec<_> = self
            .feeds
            .iter_mut()
            .filter_map(|(scope, feed)| Some((*scope, feed.binding.take()?)))
            .collect();
        for (scope, binding) in bound {
            if let Some(session) = &mut self.session {
                session.dashboard.patches.close(scope);
            }
            self.unbind(binding);
        }
    }

    fn next_chunk(&mut self, ticket: u64, scope: u64, key: PatchKey, offset: usize) {
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        let authority = session.authority;
        match session.dashboard.patches.next((scope, key), offset) {
            Some(reply) => self.reply(ticket, Ok((Some(authority), reply))),
            None => self.fail(ticket, "expiredReference"),
        }
    }

    pub(super) fn cancel_viewer(&mut self, ticket: u64) {
        let Some(session) = &mut self.session else {
            return;
        };
        let mut reading = session.dashboard.viewing.iter();
        let token = reading.find(|(_, read)| read.ticket == ticket);
        let Some(token) = token.map(|(token, _)| *token) else {
            return;
        };
        session.dashboard.viewing.remove(&token);
        let physical = session.scope;
        self.apply(physical, CANCEL, 0, token, &[], &[]);
        self.fail(ticket, "cancelled");
    }

    pub(super) fn viewer_terminal(&mut self, event: &HostEvent) {
        if let Some((binding, answer)) = &mut self.binding
            && *binding == event.token
        {
            *answer = Some(event.code);
            return;
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(read) = session.dashboard.viewing.remove(&event.token) else {
            return;
        };
        let authority = session.authority;
        let actions = matches!(read.reply, Expected::Actions(_));
        let reply = match event.code {
            0 => match read.reply {
                Expected::Actions(address) => {
                    viewer::actions::reply(&event.bytes, Uuid::new_v4(), &address)
                }
                Expected::Patch(_) if !self.feeds.contains_key(&read.scope) => {
                    Err("expiredReference")
                }
                Expected::Patch(key) => viewer::patches(&event.bytes)
                    .map(|bytes| session.dashboard.patches.start((read.scope, key), bytes)),
                expected => match self
                    .feeds
                    .get(&read.scope)
                    .and_then(|feed| feed.viewer.as_ref())
                {
                    Some(address) => {
                        let (configuration, epoch) = session.dashboard.generation();
                        let issuer = Issuer {
                            incarnation: Uuid::from_u128(self.runtime),
                            account: Uuid::from_u128(session.scope.account),
                            configuration,
                            epoch,
                            address: address.wire(),
                        };
                        viewer::reply(&expected, &event.bytes, &issuer)
                    }
                    None => Err("expiredReference"),
                },
            }
            .map_err(backend_failure),
            code if actions => Err(actions_failure(code, event.value)),
            code => Err(failure(code, event.value)),
        };
        self.reply(read.ticket, reply.map(|reply| (Some(authority), reply)));
    }
}

fn refusal(status: u32) -> &'static str {
    match status {
        FULL => "capacityExceeded",
        _ => bridge_failure(status),
    }
}

/// `GH_BRIDGE_*` terminal codes of a viewer read, as `RustBackendRuntime` maps them.
fn failure(code: u32, value: u64) -> Value {
    let viewer = |reason: Value| json!({"backend": {"_0": {"viewer": {"_0": reason}}}});
    let github = |failure: Value| viewer(json!({"gitHub": {"_0": failure}}));
    let scope = |scope| viewer(json!({"scopeMissing": {"_0": scope}}));
    match code {
        1 => backend_failure("cancelled"),
        3 => backend_failure("signedOut"),
        4 => backend_failure("responseTooLarge"),
        7 => backend_failure("denied"),
        8 => github(json!({"invalidResponse": {}})),
        9 => backend_failure("staleReference"),
        10 => backend_failure("expiredReference"),
        5 | 6 | 11 => {
            let bucket = if code == 6 { "secondary" } else { "graphQL" };
            let retry = crate::dashboard::date(value as f64 / 1000.);
            github(json!({"throttled": {"_0": {"bucket": bucket, "retryAt": retry}}}))
        }
        14 => viewer(json!({"diffRevisionChanged": {}})),
        15 => github(json!({"graphQLRejected": {}})),
        16 => github(json!({"httpStatus": {"_0": value}})),
        17 => github(json!({"transportUnavailable": {}})),
        52 if value == 1 => scope("project"),
        52 if value == 2 => scope("readOrg"),
        _ => backend_failure("unavailable"),
    }
}

/// `GH_BRIDGE_*` terminal codes of an Actions read, as `RustBackendRuntime` maps them.
fn actions_failure(code: u32, value: u64) -> Value {
    let actions = |reason: Value| json!({"backend": {"_0": {"actions": {"_0": reason}}}});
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
        18 => actions(json!({"diagnostics": {"_0": {"unsupportedCheck": {}}}})),
        19 => actions(json!({"requestStatus": {"_0": value}})),
        20 => {
            json!({"backend": {"_0": {"dashboard": {"_0": {"detail": {"_0": {"changedHead": {}}}}}}}})
        }
        _ => backend_failure("unavailable"),
    }
}
