//! The reads of one pull request scope. The host binds the scope on its first read; the bridge
//! owns the GitHub rules. Only GitHub mode can bind by address.

use super::actions::{self, actions_failure, write_reply};
use super::viewer_writes;
use super::{CANCEL, Dashboard, Engine, HostEvent, backend_failure, dashboard::bridge_failure};
use crate::Endpoint;
use crate::viewer::{self, Address, Expected, PatchKey, Request, shape::Issuer};
use serde_json::{Value, json};
use uuid::Uuid;

// `GH_BRIDGE_VIEWER_*`.
const VIEWER: u32 = 14;
const CLEAR: u32 = 3;
const BIND_ADDRESS: u32 = 13;
/// `GH_BRIDGE_FULL`.
const FULL: u32 = 3;

/// One read that the bridge is loading.
pub(super) struct Viewing {
    pub(super) ticket: u64,
    scope: u64,
    reply: Expected,
}

impl Viewing {
    fn writes(&self) -> bool {
        matches!(
            self.reply,
            Expected::Write { .. } | Expected::ViewerWrite { .. }
        )
    }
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
    pub(super) fn viewer_address(&self, scope: u64) -> Result<Address, &'static str> {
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
        // The bridge confirms a write through its write commands.
        let tag = match expected {
            Expected::Confirm { .. } => viewer_writes::WRITE,
            _ => VIEWER,
        };
        self.load_bound(ticket, scope, (tag, code), binding, &rest, expected);
    }

    /// A command of the bound viewer: its binding, the generation, then its own input.
    pub(super) fn load_bound(
        &mut self,
        ticket: u64,
        scope: u64,
        command: (u32, u32),
        binding: u64,
        rest: &[u8],
        expected: Expected,
    ) {
        let Some(session) = &self.session else {
            return self.fail(ticket, "signedOut");
        };
        let mut body = binding.to_be_bytes().to_vec();
        body.extend(session.dashboard.viewer_generation());
        body.extend(rest);
        self.load(ticket, scope, command, &body, expected);
    }

    pub(super) fn load(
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
    pub(super) fn bind(&mut self, scope: u64, address: &Address) -> Result<u64, Value> {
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

    /// Ends each waiting write before its session does. Only the bridge knows whether a POST was
    /// sent, so it answers: uncertain for a sent one, and cancelled otherwise.
    pub(super) fn end_writes(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        let viewing = session.dashboard.viewing.values();
        let writes: Vec<u64> = viewing
            .filter(|read| read.writes())
            .map(|read| read.ticket)
            .collect();
        for ticket in writes {
            self.cancel_viewer(ticket);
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
        let physical = session.scope;
        // Only the bridge knows whether a retry was already sent, so it answers for a write.
        let reading = &session.dashboard.viewing[&token];
        let write = reading.writes();
        // A write that the bridge does not answer may have been sent, so it is uncertain.
        let unanswered = match reading.reply {
            Expected::Write {
                command,
                confirm: false,
                ..
            }
            | Expected::ViewerWrite { command, .. } => {
                json!({"backend": {"_0": {"uncertain": {"command": command}}}})
            }
            _ => backend_failure("cancelled"),
        };
        if !write {
            session.dashboard.viewing.remove(&token);
        }
        self.apply(physical, CANCEL, 0, token, &[], &[]);
        let left = self
            .session
            .as_mut()
            .map(|session| &mut session.dashboard.viewing);
        if !write || left.is_some_and(|viewing| viewing.remove(&token).is_some()) {
            self.reply(ticket, Err(unanswered));
        }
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
        if let Expected::Write {
            command,
            dashboard,
            confirm,
        } = read.reply
        {
            let reply = write_reply(event, command, dashboard, confirm);
            return self.reply(read.ticket, reply.map(|reply| (Some(authority), reply)));
        }
        if let Expected::ViewerWrite { command, reply } = read.reply {
            let reply = viewer_writes::outcome(event, command, reply);
            return self.reply(read.ticket, reply.map(|reply| (Some(authority), reply)));
        }
        let actions = matches!(read.reply, Expected::Actions(_) | Expected::JobLog);
        let reply = match event.code {
            0 => match read.reply {
                Expected::Actions(address) => {
                    let id = actions::selection_id(self.runtime, event.token);
                    session.dashboard.selected(id, &address, event.value);
                    viewer::actions::reply(&event.bytes, id, &address)
                }
                Expected::JobLog => viewer::actions::log_reply(&event.bytes),
                Expected::Confirm { review } => viewer::writes::confirmed(review, &event.bytes),
                Expected::Patch(_) if !self.feeds.contains_key(&read.scope) => {
                    Err("expiredReference")
                }
                Expected::Patch(key) => match key.is_commit() {
                    true => Ok(event.bytes.to_vec()),
                    false => viewer::patches(&event.bytes),
                }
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
pub(super) fn failure(code: u32, value: u64) -> Value {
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
