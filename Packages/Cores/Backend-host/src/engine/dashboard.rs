//! The dashboard commands: `dispatchRustScheduler` and the subscription of one feed.

mod details;

use super::{CANCEL, Engine, HostEvent, Reply, SCHEDULER, backend_failure};
use crate::dashboard::{
    Configuration, Context, Listing, configuration, configure, decode, refresh,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

// `GH_BRIDGE_SCHEDULER_*`.
const CONFIGURE: u32 = 0;
const REFRESH: u32 = 1;
const DASHBOARD: u32 = 2;
/// `waitForUpdate` answers a quiet wait after this long.
const WAIT_MS: u64 = 8_000;

/// The bridge token of the scheduler command in flight, and its answer.
pub(super) type Query = Option<(u64, Option<Result<std::sync::Arc<[u8]>, u32>>)>;

/// The dashboard state of one session.
pub(super) struct Dashboard {
    configured: Option<Configuration>,
    /// A configuration ID and an epoch, as `BackendXPCGeneration` has them.
    pub(super) generation: (Uuid, u64),
    notifications: (Uuid, u64),
    /// `synchronize` requests that wait for a change: scope and deadline, by ticket.
    waiting: BTreeMap<u64, (u64, u64)>,
    /// `refresh` requests that wait for the bridge, by bridge token.
    refreshing: BTreeMap<u64, u64>,
    /// Token and ticket of the check details that the bridge is loading.
    checking: Option<(u64, u64)>,
    /// The token of the refresh that the bridge is being given.
    joining: Option<u64>,
    /// Ticket and feature of each settings read that the bridge is loading, by bridge token.
    pub(super) reading: BTreeMap<u64, (u64, &'static str)>,
    /// Viewer reads that the bridge is loading, by bridge token.
    pub(super) viewing: BTreeMap<u64, super::viewer::Viewing>,
    pub(super) patches: crate::viewer::Transfers,
}

impl Dashboard {
    pub(super) fn new() -> Self {
        Self {
            configured: None,
            // The Swift helper counts the new account as the first change.
            generation: (Uuid::new_v4(), 1),
            notifications: (Uuid::new_v4(), 1),
            waiting: BTreeMap::new(),
            refreshing: BTreeMap::new(),
            checking: None,
            joining: None,
            reading: BTreeMap::new(),
            viewing: BTreeMap::new(),
            patches: Default::default(),
        }
    }

    pub(super) fn generation(&self) -> (Uuid, u64) {
        self.generation
    }

    /// The tickets that still wait.
    pub(super) fn drain(&mut self) -> Vec<u64> {
        let waiting = std::mem::take(&mut self.waiting);
        let refreshing = std::mem::take(&mut self.refreshing);
        let reading = std::mem::take(&mut self.reading);
        waiting
            .into_keys()
            .chain(reading.into_values().map(|(ticket, _)| ticket))
            .chain(
                std::mem::take(&mut self.viewing)
                    .into_values()
                    .map(|read| read.ticket),
            )
            .chain(refreshing.into_values())
            .chain(self.checking.take().map(|(_, ticket)| ticket))
            .collect()
    }
}

/// One open scope and what its caller has received on it.
#[derive(Default)]
pub(super) struct Feed {
    /// Settings reads are bound to this kind of scope.
    pub(super) repositories: bool,
    /// Only a pull request scope has one, and then its bridge binding.
    pub(super) viewer: Option<crate::viewer::Address>,
    pub(super) binding: Option<u64>,
    diagnostics: bool,
    /// Only a dashboard scope has one.
    category: Option<&'static str>,
    /// Epoch and revision of the last delivery.
    pub(super) seen: Option<(u64, u64)>,
    snapshot: Value,
    refreshed_at: Option<Value>,
    /// Frontend handles by reference ID, each with the reference that it stands for.
    handles: BTreeMap<String, (Value, Uuid)>,
}

impl Feed {
    pub(super) fn new(
        category: Option<&'static str>,
        repositories: bool,
        diagnostics: bool,
    ) -> Self {
        Self {
            category,
            repositories,
            diagnostics,
            ..Self::default()
        }
    }

    pub(super) fn forget(&mut self) {
        let (viewer, binding) = (self.viewer.take(), self.binding);
        *self = Self::new(self.category, self.repositories, self.diagnostics);
        (self.viewer, self.binding) = (viewer, binding);
    }

    /// The reference and checks rollup of the delivered row that has `handle`.
    pub(super) fn row(&self, handle: Uuid) -> Option<(Value, String)> {
        let (reference, _) = self.handles.values().find(|(_, other)| *other == handle)?;
        let row = self.rows().find(|row| row["reference"] == *reference)?;
        Some((reference.clone(), row["checks"].as_str()?.to_owned()))
    }

    fn rows(&self) -> impl Iterator<Item = &Value> {
        let rows = self.snapshot.as_object().and_then(|cases| {
            let payload = cases.values().next()?;
            payload.get("_0").or_else(|| payload.get("lastGood"))
        });
        rows.and_then(Value::as_array).into_iter().flatten()
    }

    /// Keeps the handle of each unchanged reference and returns the rows' handles in order.
    fn references(&mut self) -> Vec<Value> {
        let rows: Vec<Value> = self.rows().cloned().collect();
        let previous = std::mem::take(&mut self.handles);
        let mut references = Vec::new();
        for row in &rows {
            let Some(id) = row["reference"]["id"].as_str() else {
                continue;
            };
            let handle = match previous.get(id) {
                Some((reference, handle)) if *reference == row["reference"] => *handle,
                _ => Uuid::new_v4(),
            };
            self.handles
                .insert(id.to_owned(), (row["reference"].clone(), handle));
            references.push(json!({"address": row["address"], "handle": handle}));
        }
        references
    }
}

fn acknowledged() -> Value {
    json!({"acknowledged": {}})
}

impl Engine {
    /// Every command of this module needs a session, and no other change of it in progress.
    pub(super) fn dashboard_command(
        &mut self,
        ticket: u64,
        scope: u64,
        authority: Option<Uuid>,
        command: &Value,
    ) {
        let cases = command.as_object().filter(|cases| cases.len() == 1);
        let name = cases
            .and_then(|cases| cases.keys().next())
            .map_or("", String::as_str);
        let session = self.session.as_ref();
        if authority.is_some_and(|expected| session.is_none_or(|s| s.authority != expected)) {
            return self.fail(ticket, "staleGeneration");
        }
        if matches!(name, "configure" | "refresh" | "dashboardChecks" | "read")
            && authority.is_none()
        {
            return self.fail(ticket, "invalidMessage");
        }
        let Some(session_authority) = session.map(|session| session.authority) else {
            return self.fail(ticket, "signedOut");
        };
        let payload = &command[name];
        match name {
            "configure" if scope == 0 => match self.configure(&payload["_0"]) {
                Ok(()) => self.reply(ticket, Ok((Some(session_authority), acknowledged()))),
                Err(reason) => self.fail(ticket, reason),
            },
            "refresh" => match (payload["_0"].as_str(), payload["afterMutation"].as_bool()) {
                (Some(category), Some(after_mutation)) => {
                    self.refresh(ticket, scope, category, after_mutation);
                }
                _ => self.fail(ticket, "invalidMessage"),
            },
            "dashboardChecks" => self.checks(ticket, scope, payload),
            "read" if payload["_0"].get("settings").is_some() => {
                self.read_settings(ticket, scope, &payload["_0"]["settings"]["_0"]);
            }
            "read" if payload["_0"].get("viewer").is_some() => {
                self.read_viewer(ticket, scope, &payload["_0"]["viewer"]["_0"]);
            }
            "read" if payload["_0"].get("actionsFeature").is_some() => {
                self.read_actions(ticket, scope, &payload["_0"]["actionsFeature"]["_0"]);
            }
            "synchronize" => match payload["wait"].as_bool() {
                Some(wait) if scope != 0 => self.synchronize(ticket, scope, wait),
                _ => self.fail(ticket, "invalidMessage"),
            },
            "configure" => self.fail(ticket, "invalidMessage"),
            // ponytail: lazy reads, writes and the other features join with their codecs.
            _ => self.fail(ticket, "unavailable"),
        }
    }

    fn configure(&mut self, change: &Value) -> Result<(), &'static str> {
        let requested = configuration(change)?;
        let session = self.session.as_ref().ok_or("signedOut")?;
        let dashboard = &session.dashboard;
        let previous = dashboard.configured.as_ref();
        let previous_generation = dashboard.generation;
        let (mut generation, mut notifications) = (previous_generation, dashboard.notifications);
        // A retry of the same change keeps what was configured first.
        let change = match previous {
            Some(previous) if previous.id == requested.id => previous.clone(),
            _ => {
                if previous.is_none_or(|previous| {
                    previous.dashboard_scope != requested.dashboard_scope
                        || requested.changes_listing(previous)
                }) {
                    generation = (requested.dashboard_scope, generation.1 + 1);
                }
                if previous.is_none_or(|previous| {
                    previous.notification_scope != requested.notification_scope
                        || requested.interval != previous.interval
                }) {
                    notifications = (requested.notification_scope, notifications.1 + 1);
                }
                requested
            }
        };
        let body = configure(&change, generation, notifications)?;
        self.query(CONFIGURE, &body)?;
        if generation != previous_generation {
            self.unbind_viewers();
        }
        if let Some(session) = &mut self.session {
            session.dashboard.configured = Some(change);
            session.dashboard.generation = generation;
            session.dashboard.notifications = notifications;
        }
        Ok(())
    }

    fn refresh(&mut self, ticket: u64, scope: u64, category: &str, after_mutation: bool) {
        if self.feeds.get(&scope).and_then(|feed| feed.category) != Some(category) {
            return self.fail(ticket, "invalidMessage");
        }
        let Some(session) = &mut self.session else {
            return self.fail(ticket, "signedOut");
        };
        let configured = session.dashboard.configured.as_ref();
        if configured.is_none_or(|configured| configured.category != category) {
            return self.fail(ticket, "unavailable");
        }
        let body = refresh(session.dashboard.generation, after_mutation);
        let physical = session.scope;
        self.next_request += 1;
        let token = self.next_request;
        session.dashboard.refreshing.insert(token, ticket);
        session.dashboard.joining = Some(token);
        let status = self.apply(physical, SCHEDULER, REFRESH, token, &[], &body);
        if let Some(session) = &mut self.session {
            session.dashboard.joining = None;
        }
        if status != 0
            && let Some(session) = &mut self.session
            && session.dashboard.refreshing.remove(&token).is_some()
        {
            self.fail(ticket, bridge_failure(status));
        }
    }

    /// The end of a refresh or of check details.
    pub(super) fn dashboard_terminal(&mut self, event: &HostEvent) {
        self.refreshed(event.token, event.code);
        self.checked(event);
    }

    /// The bridge tracks one refresh at a time. It answers at once, during `apply`, a refresh that
    /// joins the one in progress. Every other terminal also ends the earlier refreshes, which the
    /// bridge no longer tracks.
    fn refreshed(&mut self, token: u64, code: u32) {
        let Some(session) = &mut self.session else {
            return;
        };
        let refreshing = &mut session.dashboard.refreshing;
        if !refreshing.contains_key(&token) {
            return;
        }
        let finished: Vec<u64> = if session.dashboard.joining == Some(token) {
            refreshing.remove(&token).into_iter().collect()
        } else {
            let later = refreshing.split_off(&(token + 1));
            std::mem::replace(refreshing, later).into_values().collect()
        };
        let authority = session.authority;
        for ticket in finished {
            match code {
                0 => self.reply(ticket, Ok((Some(authority), acknowledged()))),
                _ => self.fail(ticket, "cancelled"),
            }
        }
    }

    fn synchronize(&mut self, ticket: u64, scope: u64, wait: bool) {
        let feed = self.feeds.get(&scope);
        if feed.is_none_or(|f| f.category.is_none() && !f.diagnostics) {
            return self.fail(ticket, "unavailable");
        }
        let waiting = self.session.as_ref().map(|s| &s.dashboard.waiting);
        if waiting.is_some_and(|waiting| waiting.values().any(|(other, _)| *other == scope)) {
            return self.fail(ticket, "alreadySubmitted");
        }
        match self.deliver(scope) {
            Ok((changed, reply)) if changed || !wait => self.reply(ticket, Ok(reply)),
            Ok(_) => {
                let deadline = self.config.clock.monotonic_ms().saturating_add(WAIT_MS);
                if let Some(session) = &mut self.session {
                    session.dashboard.waiting.insert(ticket, (scope, deadline));
                }
            }
            Err(reason) => self.fail(ticket, reason),
        }
    }

    /// The next instant at which the engine has work of its own, or zero.
    pub(super) fn next_wake(&self) -> u64 {
        let waiting = self
            .session
            .iter()
            .flat_map(|s| s.dashboard.waiting.values());
        let bridge = Some(self.bridge.wake_ms()).filter(|instant| *instant != 0);
        let deadlines = waiting.map(|(_, deadline)| *deadline);
        deadlines.chain(bridge).min().unwrap_or(0)
    }

    /// Answers each waiting `synchronize` whose feed has changed or whose time is up.
    pub(super) fn flush(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        for (ticket, (scope, deadline)) in session.dashboard.waiting.clone() {
            let reply: Reply = match self.deliver(scope) {
                Ok((false, _)) if self.config.clock.monotonic_ms() < deadline => continue,
                Ok((_, reply)) => Ok(reply),
                Err(reason) => Err(backend_failure(reason)),
            };
            if let Some(session) = &mut self.session {
                session.dashboard.waiting.remove(&ticket);
            }
            self.reply(ticket, reply);
        }
    }

    /// Brings one feed up to date. Returns whether it changed, and its state either way.
    fn deliver(&mut self, scope: u64) -> Result<(bool, (Option<Uuid>, Value)), &'static str> {
        let session = self.session.as_ref().ok_or("signedOut")?;
        let feed = self.feeds.get(&scope).ok_or("expiredReference")?;
        if feed.diagnostics {
            return self.deliver_diagnostics(scope);
        }
        let category = feed.category.ok_or("unavailable")?;
        let (authority, account) = (session.authority, session.scope.account);
        let (configuration, epoch) = session.dashboard.generation;
        let configured = session.dashboard.configured.as_ref();
        let listed = configured.is_some_and(|configured| configured.category == category);
        let generation = json!({
            "account": Uuid::from_u128(account), "configuration": configuration, "epoch": epoch,
        });
        let seen = feed.seen.filter(|seen| seen.0 == epoch);
        let (revision, listing) = if listed {
            let mut after = Vec::new();
            if let Some((_, revision)) = seen {
                after.extend(self.runtime.to_be_bytes());
                after.extend(account.to_be_bytes());
                after.extend(configuration.as_bytes());
                after.extend(epoch.to_be_bytes());
                after.extend(revision.to_be_bytes());
            }
            let bytes = self.query(DASHBOARD, &after)?;
            let context = Context {
                incarnation: Uuid::from_u128(self.runtime),
                generation: &generation,
                category,
                monotonic_ms: self.config.clock.monotonic_ms(),
                unix_ms: self.config.clock.unix_ms(),
            };
            decode(&bytes, &context)?
        } else {
            // Nothing is listed for this category.
            let loading = seen.is_none().then(|| Listing {
                snapshot: json!({"loading": {"lastGood": []}}),
                refreshed_at: None,
            });
            (0, loading)
        };
        let changed = listing.is_some();
        let feed = self.feeds.get_mut(&scope).ok_or("expiredReference")?;
        if let Some(listing) = listing {
            feed.seen = Some((epoch, revision));
            feed.snapshot = listing.snapshot;
            feed.refreshed_at = listing.refreshed_at;
        }
        let references = feed.references();
        let mut state = json!({
            "checkpoint": {
                "incarnation": Uuid::from_u128(self.runtime), "generation": generation,
                "scope": {"dashboard": {"_0": category}}, "revision": revision,
            },
            "snapshot": {"dashboard": {"_0": feed.snapshot}},
            "notifications": [],
            "changed": changed,
        });
        if let Some(refreshed_at) = &feed.refreshed_at {
            state["dashboardRefreshedAt"] = refreshed_at.clone();
        }
        let reply = json!({"feed": {"_0": state, "dashboardReferences": references}});
        Ok((changed, (Some(authority), reply)))
    }

    /// A scheduler command that the bridge answers before `apply` returns.
    fn query(&mut self, code: u32, body: &[u8]) -> Result<std::sync::Arc<[u8]>, &'static str> {
        let physical = self.session.as_ref().ok_or("signedOut")?.scope;
        self.next_request += 1;
        let token = self.next_request;
        self.query = Some((token, None));
        let status = self.apply(physical, SCHEDULER, code, token, &[], body);
        let answer = self.query.take().and_then(|(_, answer)| answer);
        match (status, answer) {
            (0, Some(Ok(bytes))) => Ok(bytes),
            (0, _) => Err("unavailable"),
            (status, _) => Err(bridge_failure(status)),
        }
    }

    pub(super) fn cancel_dashboard(&mut self, ticket: u64) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.dashboard.waiting.remove(&ticket);
        let checking = session
            .dashboard
            .checking
            .filter(|(_, other)| *other == ticket);
        if let Some((token, _)) = checking {
            session.dashboard.checking = None;
            let physical = session.scope;
            self.apply(physical, CANCEL, 0, token, &[], &[]);
            return self.fail(ticket, "cancelled");
        }
        let refreshing = &session.dashboard.refreshing;
        let token = refreshing.iter().find(|(_, other)| **other == ticket);
        let Some(token) = token.map(|(token, _)| *token) else {
            return;
        };
        session.dashboard.refreshing.remove(&token);
        let physical = session.scope;
        // The bridge cancels only the refresh that it tracks, and that ends the earlier ones too.
        if self.apply(physical, CANCEL, 0, token, &[], &[]) == 0
            && let Some(session) = &mut self.session
        {
            let later = session.dashboard.refreshing.split_off(&token);
            let earlier = std::mem::replace(&mut session.dashboard.refreshing, later);
            for other in earlier.into_values() {
                self.fail(other, "cancelled");
            }
        }
        self.fail(ticket, "cancelled");
    }

    /// GitHub rejected the token. The next `status` reads `gh` again.
    pub(super) fn end_session(&mut self) {
        let Some(mut session) = self.session.take() else {
            return;
        };
        for ticket in session.dashboard.drain() {
            self.fail(ticket, "signedOut");
        }
        self.feeds.values_mut().for_each(Feed::forget);
        self.retire(session.scope);
    }
}

/// The `BackendXPCFailure` of a bridge status.
pub(super) fn bridge_failure(status: u32) -> &'static str {
    match status {
        2 => "invalidMessage",
        5 => "staleGeneration",
        _ => "unavailable",
    }
}
