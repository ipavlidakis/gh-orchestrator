//! `RustBackendSchedulerCodec`, the host-to-bridge direction.

use serde_json::Value;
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
    /// Repository ID and trigger code.
    pub retired: Vec<(String, u8)>,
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

    // ponytail: no notification subscriptions yet. Their workflow filters need NFC
    // normalization, which is a new dependency. The notifications slice adds them.
    let subscribed = list(&settings["notifications"])?.iter().any(|rule| {
        let observed = rule["repositoryID"].as_str().is_some_and(|id| {
            let mut observed = repositories.iter();
            observed.any(|repository| repository.to_lowercase() == id)
        });
        let triggers = rule["enabledTriggers"].as_array();
        rule["enabled"] == true && observed && triggers.is_some_and(|list| !list.is_empty())
    });
    if subscribed {
        return Err("unavailable");
    }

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
    if (category == "observed" && repositories.len() > 100) || retired.len() > 96 {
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
        interval: settings["interval"].as_i64().ok_or(INVALID)?.clamp(15, 900),
        retired,
    })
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

fn generation(bytes: &mut Vec<u8>, (configuration, epoch): (Uuid, u64)) {
    bytes.extend(configuration.as_bytes());
    bytes.extend(epoch.to_be_bytes());
}

/// The body of `GH_BRIDGE_SCHEDULER_CONFIGURE`. A generation is a configuration ID and an epoch.
pub(crate) fn configure(
    change: &Configuration,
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
    bytes.push(0); // No notification subscriptions.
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
