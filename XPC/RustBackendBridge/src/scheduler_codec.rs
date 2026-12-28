use crate::MAX_BODY;
use crate::dashboard::{Input, encode_snapshot, optional_text, text};
use crate::scheduler::{Configuration, NotificationConfiguration, NotificationRepository};
use gh_rust_github_core::dashboard::recovery::{
    Checkpoint, Configuration as DashboardConfiguration, Failure, Status,
};
use gh_rust_github_core::dashboard::{DashboardCategory, DashboardGeneration, DashboardSnapshot};
use gh_rust_github_core::notifications::replay::{Cursor, Delivery, ScopeGeneration};
use gh_rust_github_core::notifications::{
    Event, EventKind, Generation, Scope, Trigger, WorkflowEvent,
};
use gh_rust_github_core::reads::{LimitKind, ReadError, SessionIdentity};
use gh_rust_github_core::settings_catalog::Repository;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const COMMAND: u32 = 19;
pub(super) const CONFIGURE: u32 = 0;
pub(super) const REFRESH: u32 = 1;
pub(super) const DASHBOARD: u32 = 2;
pub(super) const NOTIFICATIONS: u32 = 3;
pub(super) const CLOCK: u32 = 4;
pub(super) const MAX_INPUT: usize = 64 * 1024;
const TRIGGERS: [Trigger; 6] = [
    Trigger::Approval,
    Trigger::ChangesRequested,
    Trigger::PullRequestCreated,
    Trigger::NewUnresolvedReviewComment,
    Trigger::WorkflowRunCompleted,
    Trigger::WorkflowJobCompleted,
];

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
    let observed_repositories = list(&mut input, 100, |input| {
        let name = input.text()?;
        Repository::parse(name).ok()?;
        Some(name.to_owned())
    })?;
    if category != DashboardCategory::Observed && !observed_repositories.is_empty() {
        return None;
    }
    let repositories = list(&mut input, 16, |input| {
        let repository = Repository::parse(input.text()?).ok()?;
        let bits = input.byte()?;
        if bits & 0x80 != 0 || bits & 0x3f == 0 {
            return None;
        }
        let triggers = TRIGGERS
            .into_iter()
            .enumerate()
            .filter_map(|(code, trigger)| (bits & (1 << code) != 0).then_some(trigger))
            .collect();
        let (workflow_names, job_names_by_workflow) = if bits & 0x40 != 0 {
            let workflows = list(input, u8::MAX, |input| Some(input.text()?.to_owned()))?;
            let jobs = list(input, u8::MAX, |input| {
                let workflow = input.text()?.to_owned();
                let names = list(input, u8::MAX, |input| Some(input.text()?.to_owned()))?;
                Some((workflow, names.into_iter().collect()))
            })?;
            (workflows.into_iter().collect(), jobs.into_iter().collect())
        } else {
            (BTreeSet::new(), BTreeMap::new())
        };
        Some(NotificationRepository {
            repository,
            triggers,
            workflow_names,
            job_names_by_workflow,
        })
    })?;
    let retired_notifications = list(&mut input, 96, |input| {
        let repository = input.text()?;
        Repository::parse(repository).ok()?;
        let trigger = *TRIGGERS.get(usize::from(input.byte()?))?;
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
    let refreshed_at = checkpoint
        .refreshed_at
        .map_or(u64::MAX, |time| time.as_millis() as u64);
    bytes.extend(refreshed_at.to_be_bytes());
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
            bytes.push(1);
            let count = bytes.len();
            bytes.push(0);
            for occurrence in events {
                let mut encoded = Vec::new();
                cursor(&mut encoded, occurrence.cursor);
                encoded.extend(captured(occurrence.cursor)?.to_be_bytes());
                notification_event(&mut encoded, &occurrence.event)?;
                if bytes.len() + encoded.len() > MAX_BODY {
                    if bytes[count] == 0 {
                        return None;
                    }
                    break;
                }
                bytes.extend(encoded);
                bytes[count] += 1;
            }
        }
    }
    (bytes.len() <= MAX_BODY).then_some(bytes)
}

fn notification_event(bytes: &mut Vec<u8>, event: &Event) -> Option<()> {
    let code = match event.kind {
        EventKind::Approval => 0,
        EventKind::ChangesRequested => 1,
        EventKind::PullRequestCreated => 2,
        EventKind::NewUnresolvedReviewComment { .. } => 3,
        EventKind::WorkflowRunCompleted(_) => 4,
        EventKind::WorkflowJobCompleted { .. } => 5,
    };
    bytes.push(code);
    text(bytes, &event.repository)?;
    bytes.extend(event.pull_request_number.to_be_bytes());
    text(bytes, &event.pull_request_title)?;
    text(bytes, &event.pull_request_url)?;
    text(bytes, &event.target_url)?;
    optional_text(bytes, event.author_login.as_deref())?;
    match &event.kind {
        EventKind::NewUnresolvedReviewComment {
            author_login,
            body,
            file,
        } => {
            text(bytes, author_login)?;
            bytes.extend(u32::try_from(body.len()).ok()?.to_be_bytes());
            bytes.extend(body.as_bytes());
            text(bytes, file)?;
        }
        EventKind::WorkflowRunCompleted(workflow) => notification_workflow(bytes, workflow)?,
        EventKind::WorkflowJobCompleted {
            workflow,
            id,
            name,
            conclusion,
        } => {
            notification_workflow(bytes, workflow)?;
            bytes.extend(id.to_be_bytes());
            text(bytes, name)?;
            optional_text(bytes, conclusion.as_deref())?;
        }
        _ => {}
    }
    Some(())
}

fn notification_workflow(bytes: &mut Vec<u8>, workflow: &WorkflowEvent) -> Option<()> {
    bytes.extend(workflow.id.to_be_bytes());
    bytes.extend(workflow.attempt.to_be_bytes());
    text(bytes, &workflow.name)?;
    optional_text(bytes, workflow.conclusion.as_deref())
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
                    refreshed_at: Some(std::time::Duration::from_secs(3)),
                },
                after,
            )
            .unwrap()
        };
        assert_eq!(encoded(Some(current)), current.revision.to_be_bytes());
        let full = encoded(None);
        assert_eq!(&full[9..17], &3_000_u64.to_be_bytes());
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
