use gh_settings::Repository;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub state: String,
    #[serde(rename = "htmlURL")]
    pub html_url: Option<String>,
    #[serde(rename = "badgeURL")]
    pub badge_url: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Query {
    Repositories,
    Workflows(Repository),
    Jobs(Repository, Workflow),
}

impl Query {
    pub fn request(&self) -> Value {
        let repository = |repo: &Repository| json!({"owner": repo.owner(), "name": repo.name()});
        let read = match self {
            Self::Repositories => json!({"repositories": {}}),
            Self::Workflows(repo) => json!({"workflows": {"_0": repository(repo)}}),
            Self::Jobs(repo, workflow) => json!({"jobNames": {
                "_0": repository(repo),
                "workflow": {"id": workflow.id, "name": workflow.name, "path": workflow.path,
                    "state": workflow.state, "htmlURL": workflow.html_url, "badgeURL": workflow.badge_url}
            }}),
        };
        json!({"read": {"_0": {"settings": {"_0": read}}}})
    }

    pub fn decode(&self, reply: &Value) -> Option<Catalog> {
        let reply = reply.pointer("/read/_0/settings/_0")?;
        match self {
            Self::Repositories => {
                #[derive(Deserialize)]
                struct Candidate {
                    owner: String,
                    name: String,
                }
                let rows: Vec<Candidate> =
                    serde_json::from_value(reply.pointer("/repositories/_0")?.clone()).ok()?;
                Some(Catalog::Repositories(
                    rows.into_iter()
                        .filter_map(|row| Repository::new(&row.owner, &row.name))
                        .collect(),
                ))
            }
            Self::Workflows(_) => serde_json::from_value(reply.pointer("/workflows/_0")?.clone())
                .ok()
                .map(Catalog::Workflows),
            Self::Jobs(_, _) => serde_json::from_value(reply.pointer("/jobNames/_0")?.clone())
                .ok()
                .map(Catalog::Jobs),
        }
    }

    pub fn key(&self) -> String {
        match self {
            Self::Repositories => String::new(),
            Self::Workflows(repo) => repo.id(),
            Self::Jobs(repo, workflow) => format!("{}/{}", repo.id(), workflow.id),
        }
    }
}

pub enum Catalog {
    Repositories(Vec<Repository>),
    Workflows(Vec<Workflow>),
    Jobs(Vec<String>),
}

/// Encodes the notification scheduler snapshot for the signed dashboard route.
pub fn configure_notifications(
    id: uuid::Uuid,
    scope: uuid::Uuid,
    retired: &[(String, gh_settings::NotificationTrigger)],
    settings: &gh_settings::Settings,
    dashboard: uuid::Uuid,
    category: &str,
) -> Value {
    let retired: Vec<_> = retired
        .iter()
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
    json!({"configure": {"_0": {
        "id": id, "dashboardScope": dashboard, "notificationScope": scope,
        "retiredNotificationScopes": retired, "configuration": {
            "category": category, "repositories": repositories, "notifications": rules,
            "pageSize": settings.query_limits.search, "interval": settings.polling_seconds
        }
    }}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh_settings::{
        NotificationRule, NotificationTrigger, Repository, SettingsChange, SettingsDocument,
    };
    use uuid::Uuid;

    #[test]
    fn notification_snapshot_preserves_the_signed_dashboard_payload() {
        let mut document = SettingsDocument::new();
        let repository = Repository::parse("fixture/project").unwrap();
        document.apply(SettingsChange::Repositories(vec![repository.clone()]));
        let edit = NotificationRule::edit(document.settings(), &repository, |rule| {
            rule.enabled = true;
            rule.triggers = [NotificationTrigger::WorkflowJobCompleted].into();
            rule.workflows = vec!["CI".into()];
            rule.jobs_by_workflow
                .insert("CI".into(), vec!["Build".into()]);
        })
        .unwrap();
        document.apply(edit);
        let id = Uuid::from_u128(1);
        let scope = Uuid::from_u128(2);
        let dashboard = Uuid::from_u128(3);
        let settings = document.settings();

        assert_eq!(
            configure_notifications(
                id,
                scope,
                &[(repository.id(), NotificationTrigger::Approval)],
                settings,
                dashboard,
                "authored",
            ),
            json!({"configure": {"_0": {
                "id": id, "dashboardScope": dashboard, "notificationScope": scope,
                "retiredNotificationScopes": [{"repositoryID": "fixture/project", "trigger": "approval"}],
                "configuration": {
                    "category": "authored",
                    "repositories": [{"owner": "fixture", "name": "project"}],
                    "notifications": [{
                        "repositoryID": "fixture/project", "enabled": true,
                        "enabledTriggers": ["workflowJobCompleted"],
                        "workflowNameFilters": ["ci"],
                        "workflowJobNameFiltersByWorkflowName": {"ci": ["build"]}
                    }],
                    "pageSize": settings.query_limits.search, "interval": settings.polling_seconds
                }
            }}})
        );
    }
}
