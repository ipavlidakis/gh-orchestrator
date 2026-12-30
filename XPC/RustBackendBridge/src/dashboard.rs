use super::{
    Bridge, Command, FULL, INVALID, MAX_BODY, MAX_PENDING, OK, Pending, PendingWork, STALE, Scope,
};
use gh_rust_github_core::dashboard::{
    AccessKind, CatalogError, Check, DashboardAddress, DashboardCategory, DashboardGeneration,
    DashboardReference, DashboardRefresh, DashboardSnapshot, ListingCategory, Mergeable, Review,
};
use gh_rust_github_core::dashboard_details::attempts::ViewerActionsOrigin;
use gh_rust_github_core::reads::{Completion, Partition, ReadScope, SessionIdentity};
use std::sync::Arc;

pub(super) struct Work {
    scope: ReadScope,
    refresh: DashboardRefresh,
}

impl Bridge {
    pub(super) fn submit_dashboard(&mut self, command: &Command, bytes: &[u8]) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) || command.token == 0 {
            return STALE;
        }
        if self
            .pending
            .iter()
            .any(|work| matches!(work.work, PendingWork::Dashboard(_)))
        {
            return FULL;
        }
        if self
            .details
            .as_ref()
            .is_some_and(|details| details.owns_token(command.token))
        {
            return FULL;
        }
        let mut input = Input(bytes);
        let Some(generation) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let Some(category) = input.category() else {
            return INVALID;
        };
        let Some(size @ 1..=100) = input.byte() else {
            return INVALID;
        };
        let Some(count @ 0..=16) = input.byte() else {
            return INVALID;
        };
        if count != 0 && category != DashboardCategory::Observed {
            return INVALID;
        }
        let mut repositories = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let Some(name) = input.text().filter(|name| name.len() <= 200) else {
                return INVALID;
            };
            repositories.push(name);
        }
        if !input.0.is_empty() {
            return INVALID;
        }
        let category = match category {
            DashboardCategory::Authored => ListingCategory::Authored,
            DashboardCategory::ReviewRequested => ListingCategory::ReviewRequested,
            DashboardCategory::Observed => ListingCategory::Observed(&repositories),
        };
        let Some(read_scope) = self.coordinator.scope(Partition::Authenticated) else {
            return STALE;
        };
        if self.dashboard.install(generation).is_err() {
            return STALE;
        }
        let origin = self.origin.clone();
        let Ok(refresh) =
            self.dashboard
                .begin(generation, category, origin, "/graphql", i64::from(size))
        else {
            return INVALID;
        };
        self.state.entered += 1;
        self.next_dashboard(
            scope,
            command.token,
            Work {
                scope: read_scope,
                refresh,
            },
            command,
        );
        OK
    }

    fn next_dashboard(&mut self, scope: Scope, token: u64, work: Work, command: &Command) {
        if let Some(request) = work.refresh.request() {
            match self.coordinator.subscribe(work.scope, request) {
                Ok(subscription) => self.pending.push(Pending {
                    subscription,
                    scope,
                    token,
                    work: PendingWork::Dashboard(work),
                }),
                Err(error) => self.terminal(scope, token, Err(error), command, false),
            }
        } else {
            let mut bytes = Vec::new();
            let result = self.dashboard.publish_checked(work.refresh, |snapshot| {
                encode_snapshot(snapshot, &mut bytes).ok_or(CatalogError::Capacity)
            });
            let (code, payload) = match result {
                Ok(_) => (0, bytes.into()),
                Err(CatalogError::Capacity) => (4, Arc::from([])),
                Err(_) => (8, Arc::from([])),
            };
            self.emit_terminal(scope, token, code, 0, payload);
        }
    }

    pub(super) fn finish_dashboard(
        &mut self,
        scope: Scope,
        token: u64,
        mut work: Work,
        completion: Completion,
        command: &Command,
        overflow: bool,
    ) {
        let bytes = match completion.result {
            Ok(bytes) => bytes,
            Err(error) => return self.terminal(scope, token, Err(error), command, overflow),
        };
        if completion.scope != work.scope || !self.coordinator.is_current(work.scope) {
            return self.emit_terminal(scope, token, 1, 0, Arc::from([]));
        }
        if self
            .dashboard
            .accept_graphql_page(&mut work.refresh, &bytes, MAX_BODY)
            .is_err()
        {
            return self.emit_terminal(scope, token, 8, 0, Arc::from([]));
        }
        self.next_dashboard(scope, token, work, command);
    }

    pub(super) fn resolve_dashboard(&mut self, command: &Command, bytes: &[u8]) -> u32 {
        let scope = command.scope;
        if self.wire.borrow().scope != Some(scope) || command.token == 0 {
            return STALE;
        }
        if self.pending.len() >= MAX_PENDING
            || self.pending.iter().any(|p| p.token == command.token)
            || self
                .details
                .as_ref()
                .is_some_and(|details| details.owns_token(command.token))
        {
            return FULL;
        }
        let mut input = Input(bytes);
        let Some(current) = input.generation(scope.credential().session) else {
            return INVALID;
        };
        let Some(reference) = input.reference() else {
            return INVALID;
        };
        if !input.0.is_empty() {
            return INVALID;
        }
        let code = match crate::active_catalog(&self.dashboard, self.scheduler.as_ref())
            .resolve(current, &reference)
        {
            Ok(_) => 0,
            Err(CatalogError::ExpiredReference) => 10,
            Err(_) => 9,
        };
        self.state.entered += 1;
        self.emit_terminal(scope, command.token, code, 0, Arc::from([]));
        OK
    }
}

pub(super) struct Input<'a>(pub(super) &'a [u8]);

impl<'a> Input<'a> {
    pub(super) fn read<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (prefix, rest) = self.0.split_at_checked(N)?;
        self.0 = rest;
        prefix.try_into().ok()
    }

    pub(super) fn id(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.read()?))
    }

    pub(super) fn byte(&mut self) -> Option<u8> {
        self.read::<1>().map(|[value]| value)
    }

    pub(super) fn text(&mut self) -> Option<&'a str> {
        let count = u16::from_be_bytes(self.read()?) as usize;
        let (prefix, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        std::str::from_utf8(prefix).ok()
    }

    pub(super) fn generation(&mut self, account: SessionIdentity) -> Option<DashboardGeneration> {
        Some(DashboardGeneration {
            account,
            configuration: u128::from_be_bytes(self.read()?),
            epoch: u64::from_be_bytes(self.read()?),
        })
    }

    pub(super) fn category(&mut self) -> Option<DashboardCategory> {
        match self.byte()? {
            0 => Some(DashboardCategory::Authored),
            1 => Some(DashboardCategory::ReviewRequested),
            2 => Some(DashboardCategory::Observed),
            _ => None,
        }
    }

    pub(super) fn reference(&mut self) -> Option<DashboardReference> {
        let incarnation = u128::from_be_bytes(self.read()?);
        let account = SessionIdentity(u128::from_be_bytes(self.read()?));
        let generation = self.generation(account)?;
        let category = self.category()?;
        let id = u128::from_be_bytes(self.read()?);
        let address = DashboardAddress {
            owner: self.text()?.into(),
            repository: self.text()?.into(),
            number: i64::from_be_bytes(self.read()?),
        };
        let head = self.text()?.into();
        Some(DashboardReference {
            incarnation,
            generation,
            category,
            id,
            address,
            head,
        })
    }

    pub(super) fn viewer_reference(&mut self) -> Option<ViewerActionsOrigin> {
        let incarnation = u128::from_be_bytes(self.read()?);
        let account = SessionIdentity(u128::from_be_bytes(self.read()?));
        let generation = self.generation(account)?;
        let id = u128::from_be_bytes(self.read()?);
        let address = DashboardAddress {
            owner: self.text()?.into(),
            repository: self.text()?.into(),
            number: self.id()?,
        };
        let head = self.text()?.into();
        let base = match self.byte()? {
            0 => None,
            1 => Some(self.text()?.into()),
            _ => return None,
        };
        Some(ViewerActionsOrigin {
            incarnation,
            generation,
            id,
            address,
            head,
            base,
        })
    }
}

pub(super) fn encode_snapshot(snapshot: &DashboardSnapshot, output: &mut Vec<u8>) -> Option<()> {
    output.extend(u16::try_from(snapshot.rows.len()).ok()?.to_be_bytes());
    output.extend(u16::try_from(snapshot.warnings.len()).ok()?.to_be_bytes());
    for row in &snapshot.rows {
        address(output, &row.address)?;
        text(output, &row.title)?;
        optional_text(output, row.author.as_deref())?;
        text(output, &row.url)?;
        output.push(u8::from(row.is_draft));
        optional_text(output, row.created_at.as_deref())?;
        text(output, &row.updated_at)?;
        output.push(match row.review {
            Review::None => 0,
            Review::Required => 1,
            Review::Approved => 2,
            Review::ChangesRequested => 3,
        });
        output.push(match row.mergeable {
            Mergeable::Unknown => 0,
            Mergeable::Mergeable => 1,
            Mergeable::Conflicting => 2,
        });
        output.push(match row.checks {
            Check::None => 0,
            Check::Unavailable => 1,
            Check::Pending => 2,
            Check::Passing => 3,
            Check::Failing => 4,
        });
        output.push(u8::from(row.tally.is_some()));
        if let Some(tally) = row.tally {
            output.extend(tally.passed.to_be_bytes());
            output.extend(tally.total.to_be_bytes());
        }
        output.extend(row.comments.to_be_bytes());
        output.push(u8::try_from(row.labels.len()).ok()?);
        for label in &row.labels {
            text(output, &label.name)?;
            output.extend(label.color.to_be_bytes());
        }
        output.push(u8::from(row.reference.is_some()));
        if let Some(reference) = &row.reference {
            output.extend(reference.id.to_be_bytes());
            text(output, &reference.head)?;
        }
    }
    for warning in &snapshot.warnings {
        output.extend(u16::try_from(warning.page).ok()?.to_be_bytes());
        output.extend(warning.index.to_be_bytes());
        output.push(match warning.kind {
            AccessKind::DeniedRow => 0,
            AccessKind::Head => 1,
            AccessKind::Checks => 2,
        });
        output.push(u8::from(warning.address.is_some()));
        if let Some(value) = &warning.address {
            address(output, value)?;
        }
        text(output, &warning.message)?;
    }
    (output.len() <= MAX_BODY).then_some(())
}

fn address(output: &mut Vec<u8>, value: &DashboardAddress) -> Option<()> {
    text(output, &value.owner)?;
    text(output, &value.repository)?;
    output.extend(value.number.to_be_bytes());
    Some(())
}

pub(super) fn optional_text(output: &mut Vec<u8>, value: Option<&str>) -> Option<()> {
    output.push(u8::from(value.is_some()));
    if let Some(value) = value {
        text(output, value)?;
    }
    Some(())
}

pub(super) fn text(output: &mut Vec<u8>, value: &str) -> Option<()> {
    let len = u16::try_from(value.len()).ok()?;
    output.extend(len.to_be_bytes());
    output.extend(value.as_bytes());
    Some(())
}
