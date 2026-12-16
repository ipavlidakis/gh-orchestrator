use super::{Object, Value, array, boolean, field, object, string};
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
                Value::String(match self { $(Self::$variant => $value,)+ }.into())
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
        .map(|value| value.trim().to_lowercase())
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}
