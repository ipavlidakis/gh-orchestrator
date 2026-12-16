use crate::MAX_BODY;
use crate::dashboard::{Input, encode_snapshot, optional_text, text};
use crate::scheduler::{Configuration, NotificationConfiguration, NotificationRepository};
use gh_rust_github_core::dashboard::recovery::{
    Checkpoint, Configuration as DashboardConfiguration, Failure, Status,
};
use gh_rust_github_core::dashboard::{DashboardCategory, DashboardGeneration, DashboardSnapshot};
use gh_rust_github_core::notifications::replay::{Cursor, Delivery, ScopeGeneration};
use gh_rust_github_core::notifications::{EventKind, Generation, Scope, Trigger};
use gh_rust_github_core::reads::{LimitKind, ReadError, SessionIdentity};
use gh_rust_github_core::settings_catalog::Repository;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const COMMAND: u32 = 19;
pub(super) const CONFIGURE: u32 = 0;
pub(super) const REFRESH: u32 = 1;
pub(super) const DASHBOARD: u32 = 2;
pub(super) const NOTIFICATIONS: u32 = 3;
pub(super) const CLOCK: u32 = 4;
pub(super) const MAX_INPUT: usize = 4096;

pub(super) fn configuration(account: SessionIdentity, body: &[u8]) -> Option<Configuration> {
    let mut input = Input(body);
    let dashboard_generation = input.generation(account)?;
    let notifications = input.generation(account)?;
    let category = input.category()?;
    let page_size @ 1..=100 = input.byte()? else {
        return None;
    };
    let interval_seconds @ 15..=900 = input.id()? else {
        return None;
    };
    let observed_repositories = list(&mut input, 16, |input| {
        let name = input.text()?;
        Repository::parse(name).ok()?;
        Some(name.to_owned())
    })?;
    if category != DashboardCategory::Observed && !observed_repositories.is_empty() {
        return None;
    }
    let repositories = list(&mut input, 16, |input| {
        let repository = Repository::parse(input.text()?).ok()?;
        let bits @ 1..=3 = input.byte()? else {
            return None;
        };
        let triggers = [(1, Trigger::Approval), (2, Trigger::ChangesRequested)]
            .into_iter()
            .filter_map(|(bit, trigger)| (bits & bit != 0).then_some(trigger))
            .collect();
        Some(NotificationRepository {
            repository,
            triggers,
            workflow_names: BTreeSet::new(),
            job_names_by_workflow: BTreeMap::new(),
        })
    })?;
    let retired_notifications = list(&mut input, 96, |input| {
        let repository = input.text()?;
        Repository::parse(repository).ok()?;
        let trigger = match input.byte()? {
            0 => Trigger::Approval,
            1 => Trigger::ChangesRequested,
            _ => return None,
        };
        Some(Scope::new(repository, trigger))
    })?
    .into_iter()
    .collect();
    if !input.0.is_empty() {
        return None;
    }
    Some(Configuration {
        dashboard: DashboardConfiguration {
            generation: dashboard_generation,
            category,
            observed_repositories,
            page_size: i64::from(page_size),
        },
        notifications: NotificationConfiguration {
            scope: scope_generation(notifications),
            repositories,
        },
        retired_notifications,
        interval_seconds,
    })
}

fn list<'a, T>(
    input: &mut Input<'a>,
    limit: u8,
    mut read: impl FnMut(&mut Input<'a>) -> Option<T>,
) -> Option<Vec<T>> {
    let count = input.byte()?;
    if count > limit {
        return None;
    }
    (0..count).map(|_| read(input)).collect()
}

fn scope_generation(generation: DashboardGeneration) -> ScopeGeneration {
    ScopeGeneration {
        generation: Generation {
            account: generation.account,
            epoch: generation.epoch,
        },
        configuration: generation.configuration,
    }
}

pub(super) fn refresh(
    account: SessionIdentity,
    body: &[u8],
) -> Option<(DashboardGeneration, bool)> {
    let mut input = Input(body);
    let generation = input.generation(account)?;
    let after_mutation = match input.byte()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    input.0.is_empty().then_some((generation, after_mutation))
}

pub(super) fn after(body: &[u8]) -> Option<Option<Cursor>> {
    if body.is_empty() {
        return Some(None);
    }
    let mut input = Input(body);
    let incarnation = u128::from_be_bytes(input.read()?);
    let account = SessionIdentity(u128::from_be_bytes(input.read()?));
    let scope = scope_generation(input.generation(account)?);
    let revision = u64::from_be_bytes(input.read()?);
    input.0.is_empty().then_some(Some(Cursor {
        incarnation,
        scope,
        revision,
    }))
}

pub(super) fn dashboard(checkpoint: Checkpoint<'_>, after: Option<Cursor>) -> Option<Vec<u8>> {
    let mut bytes = checkpoint.revision.to_be_bytes().to_vec();
    let current = Cursor {
        incarnation: checkpoint.incarnation,
        scope: scope_generation(checkpoint.generation?),
        revision: checkpoint.revision,
    };
    if after == Some(current) {
        return Some(bytes);
    }
    match checkpoint.status {
        Status::Loading => bytes.push(0),
        Status::Ready => bytes.push(1),
        Status::Stale(failure) => {
            bytes.push(2);
            bytes.extend(
                match failure {
                    Failure::Read(ReadError::HttpStatus(status)) => *status,
                    Failure::Read(_) => 0,
                    Failure::GraphQl(_) | Failure::Catalog(_) => 1,
                }
                .to_be_bytes(),
            );
        }
        Status::Throttled(limit) => {
            bytes.extend([
                3,
                match (limit.kind, limit.resource.as_deref()) {
                    (LimitKind::Secondary, _) => 2,
                    (_, Some("core")) => 0,
                    _ => 1,
                },
            ]);
            bytes.extend(
                u64::try_from(limit.retry_at.as_millis())
                    .ok()?
                    .to_be_bytes(),
            );
        }
    }
    encode_snapshot(
        checkpoint
            .last_good
            .unwrap_or(&DashboardSnapshot::default()),
        &mut bytes,
    )?;
    Some(bytes)
}

pub(super) fn notifications(
    checkpoint: Cursor,
    delivery: Delivery,
    mut captured: impl FnMut(Cursor) -> Option<u64>,
) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    cursor(&mut bytes, checkpoint);
    match delivery {
        Delivery::Snapshot(value) => {
            bytes.push(0);
            cursor(&mut bytes, value);
        }
        Delivery::Events(events) => {
            bytes.extend([1, u8::try_from(events.len()).ok()?]);
            for occurrence in events {
                cursor(&mut bytes, occurrence.cursor);
                bytes.extend(captured(occurrence.cursor)?.to_be_bytes());
                let event = &occurrence.event;
                bytes.push(match event.kind {
                    EventKind::Approval => 0,
                    EventKind::ChangesRequested => 1,
                    _ => return None,
                });
                text(&mut bytes, &event.repository)?;
                bytes.extend(event.pull_request_number.to_be_bytes());
                text(&mut bytes, &event.pull_request_title)?;
                text(&mut bytes, &event.pull_request_url)?;
                text(&mut bytes, &event.target_url)?;
                optional_text(&mut bytes, event.author_login.as_deref())?;
            }
        }
    }
    (bytes.len() <= MAX_BODY).then_some(bytes)
}

fn cursor(bytes: &mut Vec<u8>, value: Cursor) {
    bytes.extend(value.incarnation.to_be_bytes());
    bytes.extend(value.scope.generation.account.0.to_be_bytes());
    bytes.extend(value.scope.configuration.to_be_bytes());
    bytes.extend(value.scope.generation.epoch.to_be_bytes());
    bytes.extend(value.revision.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashboard_omits_rows_only_for_its_current_checkpoint() {
        let generation = DashboardGeneration {
            account: SessionIdentity(7),
            configuration: 11,
            epoch: 13,
        };
        let current = Cursor {
            incarnation: 17,
            scope: scope_generation(generation),
            revision: 3,
        };
        let encoded = |after| {
            dashboard(
                Checkpoint {
                    incarnation: current.incarnation,
                    generation: Some(generation),
                    revision: current.revision,
                    status: &Status::Ready,
                    last_good: None,
                },
                after,
            )
            .unwrap()
        };
        assert_eq!(encoded(Some(current)), current.revision.to_be_bytes());
        let full = encoded(None);
        assert!(full.len() > std::mem::size_of::<u64>());
        for stale in [
            Cursor {
                revision: 2,
                ..current
            },
            Cursor {
                incarnation: 18,
                ..current
            },
            Cursor {
                scope: scope_generation(DashboardGeneration {
                    account: SessionIdentity(8),
                    ..generation
                }),
                ..current
            },
            Cursor {
                scope: scope_generation(DashboardGeneration {
                    epoch: 14,
                    ..generation
                }),
                ..current
            },
        ] {
            assert_eq!(encoded(Some(stale)), full);
        }
    }
}
