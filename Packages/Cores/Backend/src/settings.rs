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
