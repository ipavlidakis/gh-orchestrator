use crate::{dispatch, platform, settings};
use gh_rust_frontend::{
    frontend::Event,
    settings::{NotificationRule, NotificationTrigger, Settings},
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

pub use gh_platform_macos::notifications::{permission, repository_menu, system_settings, toolbar};

pub fn install() {
    gh_platform_macos::notifications::install(|event, value| {
        platform::update(|cx| {
            if event == 1 {
                dispatch(Event::NotificationClicked(value.to_owned()), cx);
            } else {
                settings::notification_event(event, value, cx);
            }
        });
    });
}

pub fn activate(scope: Option<Uuid>) {
    gh_platform_macos::notifications::activate(scope.map(|scope| scope.to_string()).as_deref());
}

/// Preserve every retired signal until the helper acknowledges a snapshot containing it.
pub struct Schedule {
    scope: Uuid,
    revision: u64,
    retired: BTreeMap<(String, NotificationTrigger), u64>,
}

#[derive(Clone)]
pub struct Configuration {
    pub request: Value,
    scope: Uuid,
    revision: u64,
    enabled: bool,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            scope: Uuid::new_v4(),
            revision: 0,
            retired: BTreeMap::new(),
        }
    }
}

impl Schedule {
    pub fn record(&mut self, previous: &Settings, current: &Settings) -> bool {
        let changed = previous.polling_seconds != current.polling_seconds
            || subscriptions(previous) != subscriptions(current);
        if changed {
            self.scope = Uuid::new_v4();
            self.revision = self
                .revision
                .checked_add(1)
                .expect("notification revision exhausted");
            for scope in NotificationRule::retired_scopes(previous, current) {
                self.retired.insert(scope, self.revision);
            }
        }
        changed
    }

    pub fn configuration(
        &self,
        settings: &Settings,
        dashboard: Uuid,
        category: &str,
    ) -> Configuration {
        let retired: Vec<_> = self
            .retired
            .keys()
            .map(|(repo, trigger)| json!({"repositoryID": repo, "trigger": trigger.as_str()}))
            .collect();
        let repositories: Vec<_> = settings
            .repositories
            .iter()
            .map(|repo| json!({"owner": repo.owner(), "name": repo.name()}))
            .collect();
        let rules: Vec<_> = settings.notification_rules.iter().map(|rule| {
            let triggers: Vec<_> = rule.triggers.iter().map(|trigger| trigger.as_str()).collect();
            json!({
                "repositoryID": rule.repository_id, "enabled": rule.enabled, "enabledTriggers": triggers,
                "workflowNameFilters": rule.workflows, "workflowJobNameFiltersByWorkflowName": rule.jobs_by_workflow
            })
        }).collect();
        Configuration {
            request: json!({"configure": {"_0": {
                "id": Uuid::new_v4(), "dashboardScope": dashboard, "notificationScope": self.scope,
                "retiredNotificationScopes": retired, "configuration": {
                    "category": category, "repositories": repositories, "notifications": rules,
                    "pageSize": settings.query_limits.search, "interval": settings.polling_seconds
                }
            }}}),
            scope: self.scope,
            revision: self.revision,
            enabled: !subscriptions(settings).is_empty(),
        }
    }

    pub fn acknowledge(&mut self, config: &Configuration) -> Option<Uuid> {
        self.retired
            .retain(|_, revision| *revision > config.revision);
        (config.enabled && config.scope == self.scope).then_some(config.scope)
    }
}

fn subscriptions(settings: &Settings) -> Vec<&NotificationRule> {
    settings
        .notification_rules
        .iter()
        .filter(|rule| rule.enabled && !rule.triggers.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_rust_frontend::settings::{Repository, SettingsChange, SettingsDocument};

    #[test]
    fn old_ack_cannot_activate_a_retired_scope_or_clear_a_newer_retirement() {
        let mut document = SettingsDocument::new();
        let repo = Repository::parse("fixture/project").unwrap();
        document.apply(SettingsChange::Repositories(vec![repo.clone()]));
        let edit = NotificationRule::edit(document.settings(), &repo, |rule| {
            rule.enabled = true;
        })
        .unwrap();
        document.apply(edit);
        let mut schedule = Schedule::default();
        let dashboard = Uuid::new_v4();
        let old = schedule.configuration(document.settings(), dashboard, "authored");
        let watched = document.settings().clone();
        document.apply(SettingsChange::Repositories(vec![]));
        assert!(schedule.record(&watched, document.settings()));
        assert!(schedule.record(document.settings(), &watched));
        assert_eq!(schedule.acknowledge(&old), None);
        let current = schedule.configuration(&watched, dashboard, "authored");
        assert_eq!(
            current
                .request
                .pointer("/configure/_0/retiredNotificationScopes")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            6
        );
        assert!(schedule.acknowledge(&current).is_some());
        assert!(schedule.retired.is_empty());
    }
}
