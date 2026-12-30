use gh_backend::settings::MAXIMUM_RULES;
use gh_settings::{NotificationRule, NotificationTrigger, Settings};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Preserve every retired signal until the helper acknowledges a snapshot containing it.
pub struct Schedule {
    scope: Uuid,
    revision: u64,
    retired: BTreeMap<(String, NotificationTrigger), u64>,
}

#[derive(Clone)]
pub struct Configuration {
    pub id: Uuid,
    pub settings: Settings,
    pub retired: Vec<(String, NotificationTrigger)>,
    pub scope: Uuid,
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

    pub fn configuration(&self, settings: &Settings) -> Configuration {
        Configuration {
            id: Uuid::new_v4(),
            settings: settings.clone(),
            retired: self.retired.keys().cloned().collect(),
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

/// Whether more repositories are watched than can notify, so that none does.
pub fn too_many_rules(settings: &Settings) -> bool {
    subscriptions(settings).len() > MAXIMUM_RULES
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_settings::{Repository, SettingsChange, SettingsDocument};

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
        let old = schedule.configuration(document.settings());
        let watched = document.settings().clone();
        document.apply(SettingsChange::Repositories(vec![]));
        assert!(schedule.record(&watched, document.settings()));
        assert!(schedule.record(document.settings(), &watched));
        assert_eq!(schedule.acknowledge(&old), None);
        let current = schedule.configuration(&watched);
        assert_eq!(current.retired.len(), 6);
        assert!(schedule.acknowledge(&current).is_some());
        assert!(schedule.retired.is_empty());
    }

    #[test]
    fn more_than_sixteen_watched_repositories_are_too_many() {
        let mut document = SettingsDocument::new();
        let repositories: Vec<_> = (0..17)
            .map(|index| Repository::parse(&format!("fixture/project-{index}")).unwrap())
            .collect();
        document.apply(SettingsChange::Repositories(repositories.clone()));
        for (watched, repo) in repositories.iter().enumerate() {
            assert!(!too_many_rules(document.settings()), "{watched} watched");
            let edit = NotificationRule::edit(document.settings(), repo, |rule| {
                rule.enabled = true;
            })
            .unwrap();
            document.apply(edit);
        }
        assert!(too_many_rules(document.settings()));
    }
}
