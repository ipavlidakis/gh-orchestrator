use super::{
    Object, Repository, Settings, SettingsChange, Value, array, boolean, field, object, string,
};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! triggers {
    ($($variant:ident => $value:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum NotificationTrigger { $($variant),+ }

        impl NotificationTrigger {
            pub const ALL: [Self; 6] = [$(Self::$variant),+];

            fn decode(value: &Value) -> Option<Self> {
                match string(value)? { $($value => Some(Self::$variant),)+ _ => None }
            }

            fn encode(self) -> Value {
                Value::String(self.as_str().into())
            }

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $value,)+ }
            }
        }
    };
}

triggers!(
    PullRequestCreated => "pullRequestCreated",
    Approval => "approval",
    ChangesRequested => "changesRequested",
    NewUnresolvedReviewComment => "newUnresolvedReviewComment",
    WorkflowRunCompleted => "workflowRunCompleted",
    WorkflowJobCompleted => "workflowJobCompleted",
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationRule {
    pub repository_id: String,
    pub enabled: bool,
    pub triggers: BTreeSet<NotificationTrigger>,
    pub workflows: Vec<String>,
    pub jobs_by_workflow: BTreeMap<String, Vec<String>>,
}

impl NotificationRule {
    pub fn for_repository(settings: &Settings, repository: &Repository) -> Self {
        let repository_id = repository.id();
        settings
            .notification_rules
            .iter()
            .find(|rule| rule.repository_id == repository_id)
            .cloned()
            .unwrap_or_else(|| Self {
                repository_id,
                enabled: false,
                triggers: NotificationTrigger::ALL.into(),
                workflows: Vec::new(),
                jobs_by_workflow: BTreeMap::new(),
            })
    }

    pub fn edit(
        settings: &Settings,
        repository: &Repository,
        edit: impl FnOnce(&mut Self),
    ) -> Option<SettingsChange> {
        if !settings
            .repositories
            .iter()
            .any(|saved| saved.id() == repository.id())
        {
            return None;
        }
        let mut rule = Self::for_repository(settings, repository);
        edit(&mut rule);
        rule.normalize();
        let mut rules = settings.notification_rules.clone();
        if let Some(saved) = rules
            .iter_mut()
            .find(|saved| saved.repository_id == rule.repository_id)
        {
            *saved = rule;
        } else {
            rules.push(rule);
        }
        Some(SettingsChange::NotificationRules(rules))
    }

    pub fn toggle_workflow(&mut self, workflow: &str) {
        toggle_name(&mut self.workflows, workflow);
    }

    pub fn toggle_job(&mut self, workflow: &str, job: &str) {
        toggle_name(
            self.jobs_by_workflow
                .entry(filter_name(workflow))
                .or_default(),
            job,
        );
    }

    pub fn clear_jobs(&mut self, workflow: &str) {
        self.jobs_by_workflow.remove(&filter_name(workflow));
    }

    /// Signals that must seed again, including removals coalesced before a configure.
    pub fn retired_scopes(
        previous: &Settings,
        next: &Settings,
    ) -> BTreeSet<(String, NotificationTrigger)> {
        let active: BTreeMap<_, _> = next
            .notification_rules
            .iter()
            .filter(|rule| rule.enabled)
            .map(|rule| (rule.repository_id.as_str(), rule))
            .collect();
        let mut retired = BTreeSet::new();
        for rule in previous
            .notification_rules
            .iter()
            .filter(|rule| rule.enabled)
        {
            for &trigger in &rule.triggers {
                let retained = active.get(rule.repository_id.as_str()).is_some_and(|next| {
                    next.triggers.contains(&trigger) && rule.same_filters(next, trigger)
                });
                if !retained {
                    retired.insert((rule.repository_id.clone(), trigger));
                }
            }
        }
        retired
    }

    fn same_filters(&self, other: &Self, trigger: NotificationTrigger) -> bool {
        use NotificationTrigger::*;
        let same_names = |left: &[String], right: &[String]| {
            left.len() == right.len() && left.iter().all(|name| right.contains(name))
        };
        match trigger {
            WorkflowRunCompleted => same_names(&self.workflows, &other.workflows),
            WorkflowJobCompleted => {
                same_names(&self.workflows, &other.workflows)
                    && self.jobs_by_workflow.len() == other.jobs_by_workflow.len()
                    && self.jobs_by_workflow.iter().all(|(workflow, jobs)| {
                        other
                            .jobs_by_workflow
                            .get(workflow)
                            .is_some_and(|other| same_names(jobs, other))
                    })
            }
            _ => true,
        }
    }

    pub(super) fn decode(value: &Value) -> Option<Self> {
        let fields = object(value)?;
        Some(Self {
            repository_id: string(fields.get("repositoryID")?)?.into(),
            enabled: field(fields, "enabled", false, boolean).ok()?,
            triggers: field(
                fields,
                "enabledTriggers",
                NotificationTrigger::ALL.into(),
                |value| {
                    array(value)?
                        .iter()
                        .map(NotificationTrigger::decode)
                        .collect()
                },
            )
            .ok()?,
            workflows: field(fields, "workflowNameFilters", vec![], strings).ok()?,
            jobs_by_workflow: field(
                fields,
                "workflowJobNameFiltersByWorkflowName",
                BTreeMap::new(),
                |value| {
                    object(value)?
                        .iter()
                        .map(|(key, value)| Some((key.clone(), strings(value)?)))
                        .collect()
                },
            )
            .ok()?,
        })
    }

    pub(super) fn encode(&self) -> Value {
        Value::Object(Object::from([
            (
                "repositoryID".into(),
                Value::String(self.repository_id.clone()),
            ),
            ("enabled".into(), Value::Bool(self.enabled)),
            (
                "enabledTriggers".into(),
                Value::Array(
                    self.triggers
                        .iter()
                        .map(|trigger| trigger.encode())
                        .collect(),
                ),
            ),
            (
                "workflowNameFilters".into(),
                encode_strings(&self.workflows),
            ),
            (
                "workflowJobNameFiltersByWorkflowName".into(),
                Value::Object(
                    self.jobs_by_workflow
                        .iter()
                        .map(|(name, jobs)| (name.clone(), encode_strings(jobs)))
                        .collect(),
                ),
            ),
        ]))
    }

    pub(super) fn normalize(&mut self) {
        self.repository_id = self.repository_id.trim().to_lowercase();
        self.workflows = normalized_names(std::mem::take(&mut self.workflows));
        self.jobs_by_workflow = std::mem::take(&mut self.jobs_by_workflow)
            .into_iter()
            .filter_map(|(workflow, jobs)| {
                let workflow = workflow.trim().to_lowercase();
                let jobs = normalized_names(jobs);
                (!workflow.is_empty() && !jobs.is_empty()).then_some((workflow, jobs))
            })
            .collect();
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    array(value)?
        .iter()
        .map(|value| Some(string(value)?.to_owned()))
        .collect()
}

fn encode_strings(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

fn normalized_names(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .map(|value| filter_name(&value))
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}

fn filter_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn toggle_name(names: &mut Vec<String>, name: &str) {
    let name = filter_name(name);
    if let Some(index) = names.iter().position(|saved| *saved == name) {
        names.remove(index);
    } else if !name.is_empty() {
        names.push(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SettingsDocument;

    #[test]
    fn edits_keep_stock_defaults_and_normalize_each_workflows_jobs() {
        let repository = Repository::parse("Fixture/Project").unwrap();
        let mut document = SettingsDocument::new();
        assert!(NotificationRule::edit(document.settings(), &repository, |_| {}).is_none());
        document.apply(SettingsChange::Repositories(vec![repository.clone()]));
        let edit = NotificationRule::edit(document.settings(), &repository, |rule| {
            assert_eq!(rule.triggers, NotificationTrigger::ALL.into());
            rule.enabled = true;
            rule.toggle_workflow("   Build  ");
            rule.toggle_job("Build", " Test ");
            rule.toggle_job(" Deploy ", " Upload ");
            rule.toggle_job(" DEPLOY", "UPload");
        })
        .unwrap();
        document.apply(edit);
        let reopened = SettingsDocument::decode(&document.encode()).unwrap();
        let saved = NotificationRule::for_repository(reopened.settings(), &repository);
        assert!(saved.enabled);
        assert_eq!(saved.repository_id, "fixture/project");
        assert_eq!(saved.workflows, ["build"]);
        assert_eq!(
            saved.jobs_by_workflow,
            BTreeMap::from([("build".into(), vec!["test".into()])])
        );
    }

    #[test]
    fn retires_changed_signal_only_and_records_removal_before_readd() {
        let repo = Repository::parse("Fixture/Project").unwrap();
        let mut document = SettingsDocument::new();
        document.apply(SettingsChange::Repositories(vec![repo.clone()]));
        let update =
            NotificationRule::edit(document.settings(), &repo, |rule| rule.enabled = true).unwrap();
        document.apply(update);
        let previous = document.settings().clone();
        let update = NotificationRule::edit(document.settings(), &repo, |rule| {
            rule.toggle_job("Build", "Test")
        })
        .unwrap();
        document.apply(update);
        assert_eq!(
            NotificationRule::retired_scopes(&previous, document.settings()),
            [(repo.id(), NotificationTrigger::WorkflowJobCompleted)].into()
        );

        let edited = document.settings().clone();
        document.apply(SettingsChange::Repositories(vec![]));
        let retired = NotificationRule::retired_scopes(&edited, document.settings());
        document.apply(SettingsChange::Repositories(vec![repo.clone()]));
        assert_eq!(retired.len(), 6);
        assert!(!NotificationRule::for_repository(document.settings(), &repo).enabled);
        assert!(document.settings().notification_rules.is_empty());
    }

    /// Linux and Windows show no rule editor, so what they save must keep the
    /// rules of a document from macOS.
    #[test]
    fn changes_without_a_rule_editor_keep_the_saved_rules() {
        let repo = Repository::parse("Fixture/Project").unwrap();
        let mut document = SettingsDocument::new();
        document.apply(SettingsChange::Repositories(vec![repo.clone()]));
        let update = NotificationRule::edit(document.settings(), &repo, |rule| {
            rule.enabled = true;
            rule.toggle_workflow("Build");
            rule.toggle_job("Build", "Test");
        })
        .unwrap();
        document.apply(update);

        let mut reopened = SettingsDocument::decode(&document.encode()).unwrap();
        let rules = reopened.settings().notification_rules.clone();
        let other = Repository::parse("fixture/tools").unwrap();
        for change in [
            SettingsChange::StartAtLogin(true),
            SettingsChange::PollingSeconds(120),
            SettingsChange::Repositories(vec![repo.clone(), other]),
            SettingsChange::Repositories(vec![repo]),
        ] {
            reopened.apply(change);
            let saved = SettingsDocument::decode(&reopened.encode()).unwrap();
            assert_eq!(saved.settings().notification_rules, rules);
        }
    }
}
