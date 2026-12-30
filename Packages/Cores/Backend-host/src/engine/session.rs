//! The one session: the `gh` read, the account check and the end of the replaced account.

use super::{
    CANCELLED, CAPABILITIES, Check, Dashboard, ENGINE_CAPABILITIES, Engine, GITHUB_API, INSTALL,
    INTEGRATED, Input, Kind, Output, RETIRE, Reply, SIGNED_OUT, SUBMIT, Session, backend_failure,
};
use crate::Endpoint;
use crate::credentials::{CliFailure, Token};
use gh_rust_backend_bridge::host::{HostEvent, HostScope};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use uuid::Uuid;

impl Engine {
    pub(super) fn ready(&self, expected: Option<Uuid>) -> Reply {
        let Some(session) = &self.session else {
            return Err(backend_failure("signedOut"));
        };
        if expected.is_some_and(|expected| expected != session.authority) {
            return Err(backend_failure("staleGeneration"));
        }
        let ready = json!({"ready": {"version": 2, "capabilities": ENGINE_CAPABILITIES, "account": session.login}});
        Ok((Some(session.authority), ready))
    }

    pub(super) fn read_token(&mut self, ticket: u64, kind: Kind) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (credentials, flag) = (self.config.credentials.clone(), cancel.clone());
        let panicked = Input::Token(ticket, Err(CliFailure::Unusable));
        if self.spawn(panicked, move || {
            Input::Token(ticket, credentials.token(&flag))
        }) {
            self.reading.insert(ticket, (kind, cancel));
        } else {
            self.reply(ticket, Err(backend_failure("capacityExceeded")));
        }
    }

    /// `gh` answered. This change now owns the session and retires every other request.
    pub(super) fn token(&mut self, ticket: u64, token: Result<Token, CliFailure>) {
        let Some((kind, _)) = self.reading.remove(&ticket) else {
            return;
        };
        for (other, (_, cancel)) in std::mem::take(&mut self.reading) {
            cancel.store(true, Ordering::Release);
            self.reply(other, Err(backend_failure("staleGeneration")));
        }
        if let Some(check) = self.check.take() {
            self.retire(check.scope);
            self.reply(check.ticket, Err(backend_failure("staleGeneration")));
        }
        self.end_writes();
        self.epoch += 1;
        self.feeds.clear();
        if self.output.send(Output::SessionChanging).is_err() {
            return;
        }
        // The old account ends before GitHub sees the new token.
        if let Some(mut session) = self.session.take() {
            for other in session.dashboard.drain() {
                self.fail(other, "staleGeneration");
            }
            self.retire(session.scope);
        }
        let token = match token {
            Ok(token) => token,
            Err(failure) => return self.reply(ticket, Err(token_failure(failure))),
        };
        let scope = HostScope {
            runtime: self.runtime,
            account: Uuid::new_v4().as_u128(),
            lease: Uuid::new_v4().as_u128(),
        };
        let (mode, port) = match self.config.endpoint {
            Endpoint::GitHub => (INTEGRATED | CAPABILITIES | GITHUB_API, 0),
            Endpoint::Loopback(port) => (INTEGRATED | CAPABILITIES, u32::from(port)),
        };
        self.next_request += 1;
        let request = self.next_request;
        self.check = Some(Check {
            ticket,
            kind,
            token,
            scope,
            request,
        });
        if self.apply(scope, INSTALL, port, mode, &[], &[]) != 0
            || self.apply(scope, SUBMIT, 0, request, &[], &[]) != 0
        {
            self.fail_check(cli_failure("unverified"));
        }
    }

    pub(super) fn retire(&mut self, scope: HostScope) {
        self.apply(scope, RETIRE, 0, 0, &[], &[]);
    }

    pub(super) fn fail_check(&mut self, failure: Value) {
        if let Some(check) = self.check.take() {
            self.retire(check.scope);
            self.reply(check.ticket, Err(failure));
        }
    }

    /// The bridge answered the account check, or something else.
    pub(super) fn account_checked(&mut self, event: &HostEvent) {
        if self
            .check
            .as_ref()
            .is_none_or(|check| check.request != event.token)
        {
            return;
        }
        let login = serde_json::from_slice::<Value>(&event.bytes)
            .ok()
            .and_then(|account| account.get("login")?.as_str().map(str::to_owned))
            .filter(|login| event.code == 0 && !login.is_empty());
        let Some(login) = login else {
            return self.fail_check(match event.code {
                SIGNED_OUT => cli_failure("rejected"),
                CANCELLED => backend_failure("cancelled"),
                _ => cli_failure("unverified"),
            });
        };
        let Some(check) = self.check.take() else {
            return;
        };
        self.session = Some(Session {
            token: check.token,
            login: login.clone(),
            authority: Uuid::new_v4(),
            scope: check.scope,
            dashboard: Dashboard::new(self.epoch),
            history: Arc::default(),
        });
        let reply = match check.kind {
            Kind::Connect => Ok((None, json!({"authorized": {"account": login}}))),
            Kind::Status(expected) => self.ready(expected),
        };
        self.reply(check.ticket, reply);
    }
}

fn cli_failure(name: &str) -> Value {
    json!({"gitHubCLI": {"_0": name}})
}

fn token_failure(failure: CliFailure) -> Value {
    cli_failure(match failure {
        CliFailure::Missing => "missing",
        CliFailure::LoggedOut => "loggedOut",
        CliFailure::Outdated => "outdated",
        CliFailure::TimedOut => "timedOut",
        CliFailure::Unusable => "unusable",
        CliFailure::Cancelled => return backend_failure("cancelled"),
    })
}
