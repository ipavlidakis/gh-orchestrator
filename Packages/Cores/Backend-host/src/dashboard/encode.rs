//! `RustBackendSchedulerCodec`, the host-to-bridge direction.

use crate::platform::canonical;
use gh_backend::settings::MAXIMUM_RULES;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// The parts of a `BackendXPCConfigurationChange` that the host reads.
#[derive(Clone, PartialEq)]
pub(crate) struct Configuration {
    pub id: Uuid,
    pub dashboard_scope: Uuid,
    pub notification_scope: Uuid,
    pub category: String,
    /// `owner/name`, in the order of the settings.
    pub repositories: Vec<String>,
    pub page_size: i64,
    pub interval: i64,
    pub subscriptions: Vec<Subscription>,
    /// Repository ID and trigger code.
    pub retired: Vec<(String, u8)>,
}

/// The enabled rule of one observed repository.
#[derive(Clone, PartialEq)]
pub(crate) struct Subscription {
    repository: String,
    /// One bit for each trigger code.
    triggers: u8,
    workflows: BTreeSet<String>,
    jobs: BTreeMap<String, BTreeSet<String>>,
}

impl Configuration {
    pub fn changes_listing(&self, previous: &Self) -> bool {
        (&self.category, &self.repositories, self.page_size)
            != (
                &previous.category,
                &previous.repositories,
                previous.page_size,
            )
    }
}

/// Reads one change. The error is the name of a `BackendXPCFailure`.
pub(crate) fn configuration(change: &Value) -> Result<Configuration, &'static str> {
    const INVALID: &str = "invalidMessage";
    let uuid = |name: &str| {
        let text = change[name].as_str().ok_or(INVALID)?;
        Uuid::parse_str(text).map_err(|_| INVALID)
    };
    let list = |value: &Value| value.as_array().cloned().ok_or(INVALID);
    let settings = &change["configuration"];
    let category = settings["category"].as_str().ok_or(INVALID)?;
    category_code(category).ok_or(INVALID)?;
    let repositories = list(&settings["repositories"])?
        .iter()
        .map(|repository| {
            let owner = repository["owner"].as_str().ok_or(INVALID)?;
            let name = repository["name"].as_str().ok_or(INVALID)?;
            Ok(format!("{owner}/{name}"))
        })
        .collect::<Result<Vec<_>, &str>>()?;

    let subscriptions = subscriptions(&repositories, &list(&settings["notifications"])?)?;

    let mut retired = list(&change["retiredNotificationScopes"])?
        .iter()
        .map(|scope| {
            let repository = scope["repositoryID"].as_str().ok_or(INVALID)?;
            let trigger = scope["trigger"].as_str().ok_or(INVALID)?;
            let code = trigger_code(trigger).ok_or(INVALID)?;
            Ok((repository.to_owned(), code))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    retired.sort();
    // Only more than 16 rules can retire more than the bridge takes at once.
    retired.truncate(96);
    if category == "observed" && repositories.len() > 100 {
        return Err("capacityExceeded");
    }
    let page_size = settings["pageSize"].as_i64().ok_or(INVALID)?;
    if !(1..=100).contains(&page_size) {
        return Err(INVALID);
    }
    Ok(Configuration {
        id: uuid("id")?,
        dashboard_scope: uuid("dashboardScope")?,
        notification_scope: uuid("notificationScope")?,
        repositories: if category == "observed" {
            repositories
        } else {
            Vec::new()
        },
        category: category.to_owned(),
        page_size,
        subscriptions,
        interval: settings["interval"].as_i64().ok_or(INVALID)?.clamp(15, 900),
        retired,
    })
}

fn subscriptions(
    repositories: &[String],
    rules: &[Value],
) -> Result<Vec<Subscription>, &'static str> {
    const INVALID: &str = "invalidMessage";
    let names = |value: &Value| {
        let values = value.as_array().ok_or(INVALID)?.iter();
        values
            .map(|name| name.as_str().map(canonical).ok_or(INVALID))
            .collect::<Result<BTreeSet<_>, _>>()
    };
    let mut subscriptions = Vec::new();
    for repository in repositories {
        let id = repository.to_lowercase();
        let rule = rules
            .iter()
            .find(|rule| rule["repositoryID"] == id.as_str());
        let Some(rule) = rule.filter(|rule| rule["enabled"] == true) else {
            continue;
        };
        let mut triggers = 0;
        for name in rule["enabledTriggers"].as_array().ok_or(INVALID)? {
            triggers |= 1 << name.as_str().and_then(trigger_code).ok_or(INVALID)?;
        }
        if triggers == 0 {
            continue;
        }
        let jobs = rule["workflowJobNameFiltersByWorkflowName"]
            .as_object()
            .ok_or(INVALID)?
            .iter()
            .map(|(workflow, jobs)| Ok((canonical(workflow), names(jobs)?)))
            .collect::<Result<_, &str>>()?;
        subscriptions.push(Subscription {
            repository: repository.clone(),
            triggers,
            workflows: names(&rule["workflowNameFilters"])?,
            jobs,
        });
    }
    Ok(subscriptions)
}

fn category_code(category: &str) -> Option<u8> {
    ["authored", "reviewRequested", "observed"]
        .iter()
        .position(|name| *name == category)
        .map(|code| code as u8)
}

fn trigger_code(trigger: &str) -> Option<u8> {
    [
        "approval",
        "changesRequested",
        "pullRequestCreated",
        "newUnresolvedReviewComment",
        "workflowRunCompleted",
        "workflowJobCompleted",
    ]
    .iter()
    .position(|name| *name == trigger)
    .map(|code| code as u8)
}

fn text(bytes: &mut Vec<u8>, value: &str) -> Result<(), &'static str> {
    let count = u16::try_from(value.len()).map_err(|_| "capacityExceeded")?;
    bytes.extend(count.to_be_bytes());
    bytes.extend(value.as_bytes());
    Ok(())
}

fn count(bytes: &mut Vec<u8>, value: usize) -> Result<(), &'static str> {
    bytes.push(u8::try_from(value).map_err(|_| "capacityExceeded")?);
    Ok(())
}

fn filters(bytes: &mut Vec<u8>, names: &BTreeSet<String>) -> Result<(), &'static str> {
    count(bytes, names.len())?;
    names.iter().try_for_each(|name| text(bytes, name))
}

fn generation(bytes: &mut Vec<u8>, (configuration, epoch): (Uuid, u64)) {
    bytes.extend(configuration.as_bytes());
    bytes.extend(epoch.to_be_bytes());
}

/// The body of `GH_BRIDGE_SCHEDULER_CONFIGURE`. A generation is a configuration ID and an epoch.
/// Rules that the bridge cannot take are all left out, so that the dashboard still loads.
pub(crate) fn configure(
    change: &Configuration,
    dashboard: (Uuid, u64),
    notifications: (Uuid, u64),
) -> Result<Vec<u8>, &'static str> {
    let rules = &change.subscriptions;
    Some(rules.as_slice())
        .filter(|rules| rules.len() <= MAXIMUM_RULES)
        .and_then(|rules| encode(change, rules, dashboard, notifications).ok())
        .map_or_else(|| encode(change, &[], dashboard, notifications), Ok)
}

fn encode(
    change: &Configuration,
    subscriptions: &[Subscription],
    dashboard: (Uuid, u64),
    notifications: (Uuid, u64),
) -> Result<Vec<u8>, &'static str> {
    let mut bytes = Vec::new();
    generation(&mut bytes, dashboard);
    generation(&mut bytes, notifications);
    let category = category_code(&change.category).ok_or("invalidMessage")?;
    bytes.extend([category, change.page_size as u8]);
    bytes.extend(change.interval.to_be_bytes());
    bytes.push(change.repositories.len() as u8);
    for repository in &change.repositories {
        text(&mut bytes, repository)?;
    }
    bytes.push(subscriptions.len() as u8);
    for subscription in subscriptions {
        text(&mut bytes, &subscription.repository)?;
        if subscription.workflows.is_empty() && subscription.jobs.is_empty() {
            bytes.push(subscription.triggers);
        } else {
            bytes.push(subscription.triggers | 0x40);
            filters(&mut bytes, &subscription.workflows)?;
            count(&mut bytes, subscription.jobs.len())?;
            for (workflow, jobs) in &subscription.jobs {
                text(&mut bytes, workflow)?;
                filters(&mut bytes, jobs)?;
            }
        }
    }
    bytes.push(change.retired.len() as u8);
    for (repository, trigger) in &change.retired {
        text(&mut bytes, repository)?;
        bytes.push(*trigger);
    }
    if bytes.len() > 64 * 1024 {
        return Err("capacityExceeded");
    }
    Ok(bytes)
}

/// The body of `GH_BRIDGE_SCHEDULER_REFRESH`.
pub(crate) fn refresh(dashboard: (Uuid, u64), after_mutation: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    generation(&mut bytes, dashboard);
    bytes.push(u8::from(after_mutation));
    bytes
}
