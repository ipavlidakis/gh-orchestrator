use crate::support::access;
use gh_models::dashboard::BackendFailure;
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

/// Starts the key of every repository check. Repository names cannot contain it.
pub const CHECK_PREFIX: char = '?';

/// The most watched repositories that the runtime takes notification rules for.
pub const MAXIMUM_RULES: usize = 16;

#[derive(Clone, Debug)]
pub enum Query {
    Repositories,
    /// Checks that the account can read this repository.
    Repository(Repository),
    Workflows(Repository),
    Jobs(Repository, Workflow),
}

impl Query {
    pub fn request(&self) -> Value {
        let repository = |repo: &Repository| json!({"owner": repo.owner(), "name": repo.name()});
        let read = match self {
            Self::Repositories => json!({"repositories": {}}),
            Self::Repository(repo) => json!({"repository": {"_0": repository(repo)}}),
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
        #[derive(Deserialize)]
        struct Candidate {
            owner: String,
            name: String,
        }
        match self {
            Self::Repository(_) => {
                let row: Candidate =
                    serde_json::from_value(reply.pointer("/repository/_0")?.clone()).ok()?;
                Repository::new(&row.owner, &row.name).map(Catalog::Repository)
            }
            Self::Repositories => {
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
            // A repository's workflows use its plain ID.
            Self::Repository(repo) => format!("{CHECK_PREFIX}{}", repo.id()),
            Self::Workflows(repo) => repo.id(),
            Self::Jobs(repo, workflow) => format!("{}/{}", repo.id(), workflow.id),
        }
    }
}

pub enum Catalog {
    Repositories(Vec<Repository>),
    /// The checked repository with GitHub's spelling.
    Repository(Repository),
    Workflows(Vec<Workflow>),
    Jobs(Vec<String>),
}

/// Explains a failed Settings read. Only a repository check has its own messages for a status.
pub(crate) fn failure(value: &Value) -> BackendFailure {
    let request = |status, message: &str| BackendFailure::Request {
        status,
        message: message.into(),
    };
    let reason = &value["reason"];
    if let Some(denial) = reason.pointer("/denied/_0").and_then(Value::as_str) {
        return match denial {
            "oauthAppRestricted" => request(None, access::OAUTH_APP_RESTRICTED),
            "samlRequired" => request(None, access::SAML_REQUIRED),
            "ipNotAllowed" => request(
                None,
                "This organization’s IP allow list blocked the request. Connect to an allowed network or VPN and try again.",
            ),
            _ => BackendFailure::AccessDenied,
        };
    }
    if value["feature"] != "repository" {
        return BackendFailure::Unavailable;
    }
    let status = reason
        .pointer("/requestStatus/_0")
        .and_then(Value::as_u64)
        .and_then(|status| u16::try_from(status).ok());
    match status {
        Some(301 | 302 | 307 | 308) => request(
            None,
            "This repository was renamed or moved. Enter its current owner and name.",
        ),
        Some(403) => BackendFailure::AccessDenied,
        Some(404) => request(
            None,
            "GitHub could not find this repository, or your account cannot access it. Check the owner and name.",
        ),
        Some(_) => request(status, "GitHub could not check this repository."),
        None => match crate::dashboard::tag(reason) {
            "invalidRepository" => request(None, "Enter a repository as owner/name."),
            "invalidResponse" => request(None, "GitHub could not check this repository."),
            _ => BackendFailure::Unavailable,
        },
    }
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
    fn repository_check_keeps_the_canonical_name_and_explains_each_failure() {
        let query = Query::Repository(Repository::parse("orbit/app").unwrap());
        assert_eq!(
            query.request(),
            json!({"read": {"_0": {"settings": {"_0":
                {"repository": {"_0": {"owner": "orbit", "name": "app"}}}}}}})
        );
        let reply = json!({"read": {"_0": {"settings": {"_0":
            {"repository": {"_0": {"owner": "Orbit", "name": "App"}}}}}}});
        assert!(matches!(
            query.decode(&reply),
            Some(Catalog::Repository(repo)) if repo.full_name() == "Orbit/App"
        ));

        let message = |feature: &str, reason: Value| {
            let value = json!({"backend": {"_0": {"settings": {"_0":
                {"feature": feature, "reason": reason}}}}});
            crate::dashboard::failure(&value)
        };
        let status = |status: u16| json!({"requestStatus": {"_0": status}});
        let denied = |reason: &str| json!({"denied": {"_0": reason}});
        for (reason, expected) in [
            (status(404), "could not find this repository"),
            (status(301), "renamed or moved"),
            (denied("samlRequired"), "SAML single sign-on"),
            (denied("ipNotAllowed"), "IP allow list"),
            (
                denied("oauthAppRestricted"),
                "has not approved the OAuth app",
            ),
            (json!({"invalidRepository": {}}), "owner/name"),
        ] {
            assert!(matches!(
                message("repository", reason),
                BackendFailure::Request { status: None, message } if message.contains(expected)
            ));
        }
        assert_eq!(
            message("repository", status(403)),
            BackendFailure::AccessDenied
        );
        assert!(matches!(
            message("repository", status(502)),
            BackendFailure::Request {
                status: Some(502),
                ..
            }
        ));
        for (feature, reason) in [
            ("repository", json!({"unavailable": {}})),
            ("workflows", status(404)),
        ] {
            assert_eq!(message(feature, reason), BackendFailure::Unavailable);
        }
    }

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
