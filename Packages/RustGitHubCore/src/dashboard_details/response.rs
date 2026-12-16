use super::actions::{
    CheckContext, CheckContexts, JobPage, WorkflowJob, WorkflowMetadata, WorkflowReference,
    WorkflowStep,
};
use super::{DetailError, DetailFields, DetailResult, ExternalCheck, ReviewComment};
use crate::json::{self, Value, swift_integer};
use std::collections::BTreeMap;
use std::time::SystemTime;

pub(super) struct Decoder<'a, F> {
    pub fields: &'a F,
    pub max_bytes: usize,
}

pub(super) struct CheckRuns {
    pub runs: Vec<CheckRun>,
    pub total_count: Option<i64>,
}

pub(super) struct CheckRun {
    pub head: String,
    pub context: CheckContext,
}

pub(super) struct CommitStatuses {
    pub sha: String,
    pub checks: Vec<ExternalCheck>,
    pub total_count: Option<i64>,
}

impl<F: DetailFields> Decoder<'_, F> {
    pub fn check_runs(&self, bytes: &[u8]) -> Result<CheckRuns, DetailError> {
        let response = self.parse(bytes)?;
        let runs = required(&response, "check_runs", Value::as_array)?
            .iter()
            .map(|run| {
                let app = self.app(optional(run, "app", object)?)?;
                self.date(run, "completed_at")?;
                Ok(CheckRun {
                    head: required(run, "head_sha", Value::as_str)?.to_owned(),
                    context: CheckContext {
                        actions: app.slug == Some("github-actions"),
                        workflow: None,
                        check: ExternalCheck {
                            name: required(run, "name", Value::as_str)?.to_owned(),
                            status: required(run, "status", Value::as_str)?.to_owned(),
                            conclusion: text(run, "conclusion")?,
                            details_url: self.url(run, "details_url")?,
                            summary: app.name,
                            actions_target: None,
                        },
                    },
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(CheckRuns {
            runs,
            total_count: optional(&response, "total_count", swift_integer)?,
        })
    }

    pub fn statuses(&self, bytes: &[u8]) -> Result<CommitStatuses, DetailError> {
        let response = self.parse(bytes)?;
        let sha = required(&response, "sha", Value::as_str)?.to_owned();
        let checks = required(&response, "statuses", Value::as_array)?
            .iter()
            .map(|status| {
                Ok(ExternalCheck {
                    name: required(status, "context", Value::as_str)?.to_owned(),
                    status: required(status, "state", Value::as_str)?.to_owned(),
                    conclusion: None,
                    details_url: self.url(status, "target_url")?,
                    summary: text(status, "description")?,
                    actions_target: None,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(CommitStatuses {
            sha,
            checks,
            total_count: optional(&response, "total_count", swift_integer)?,
        })
    }

    pub fn confirm(&self, bytes: &[u8], head: &str) -> Result<(), DetailError> {
        let response = self.parse(bytes)?;
        require_head(pull_request(&response)?, head)
    }

    pub fn comments(&self, bytes: &[u8], head: &str) -> Result<DetailResult, DetailError> {
        let response = self.parse(bytes)?;
        let pull = pull_request(&response)?;
        let threads = required(pull, "reviewThreads", object)?;
        let mut thread_count = 0;
        let mut comments = Vec::new();
        for thread in required(threads, "nodes", Value::as_array)? {
            let resolved = required(thread, "isResolved", Value::as_bool)?;
            let outdated = required(thread, "isOutdated", Value::as_bool)?;
            let path = optional(thread, "path", Value::as_str)?;
            let unresolved = !resolved && !outdated;
            thread_count += usize::from(unresolved);
            if let Some(connection) = optional(thread, "comments", object)? {
                for comment in required(connection, "nodes", Value::as_array)? {
                    let mapped = self.comment(comment, path)?;
                    if unresolved && let Some(comment) = mapped {
                        comments.push(comment);
                    }
                }
            }
        }
        require_head(pull, head)?;
        Ok(DetailResult::ReviewComments {
            thread_count,
            comments,
        })
    }

    pub fn fallback(&self, bytes: &[u8], head: &str) -> Result<CheckContexts, DetailError> {
        let response = self.parse(bytes)?;
        let pull = pull_request(&response)?;
        let rollup = pull
            .get("statusCheckRollup")
            .ok_or(DetailError::InvalidResponse("statusCheckRollup"))?;
        let mut runs = Vec::new();
        let mut statuses = Vec::new();
        let mut is_complete = rollup.is_null();
        if !rollup.is_null() {
            optional(rollup, "state", Value::as_str)?;
            let contexts = required(rollup, "contexts", object)?;
            if let Some(page) = optional(contexts, "pageInfo", object)? {
                is_complete = optional(page, "hasNextPage", Value::as_bool)? == Some(false);
            }
            for node in required(contexts, "nodes", Value::as_array)? {
                let kind = required(node, "__typename", Value::as_str)?;
                let suite = optional(node, "checkSuite", object)?;
                let app = self.app(
                    suite
                        .map(|suite| optional(suite, "app", object))
                        .transpose()?
                        .flatten(),
                )?;
                let workflow = suite
                    .map(|suite| optional(suite, "workflowRun", object))
                    .transpose()?
                    .flatten();
                let workflow = workflow
                    .map(|workflow| -> Result<_, DetailError> {
                        let metadata = optional(workflow, "workflow", object)?;
                        Ok(WorkflowReference {
                            id: required(workflow, "databaseId", swift_integer)?,
                            url: self.url(workflow, "url")?,
                            name: metadata
                                .map(|metadata| text(metadata, "name"))
                                .transpose()?
                                .flatten(),
                        })
                    })
                    .transpose()?;
                self.date(node, "completedAt")?;
                let name = text(node, "name")?;
                let status = text(node, "status")?;
                let conclusion = text(node, "conclusion")?;
                let details_url = self.url(node, "detailsUrl")?;
                let context = text(node, "context")?;
                let state = text(node, "state")?;
                let target_url = self.url(node, "targetUrl")?;
                let description = text(node, "description")?;

                match (kind, name, status, context, state) {
                    ("CheckRun", Some(name), Some(status), _, _) => {
                        runs.push(CheckContext {
                            actions: app.slug == Some("github-actions"),
                            workflow,
                            check: ExternalCheck {
                                name,
                                status,
                                conclusion,
                                details_url,
                                summary: app.name,
                                actions_target: None,
                            },
                        });
                    }
                    ("StatusContext", _, _, Some(name), Some(status)) => {
                        statuses.push(ExternalCheck {
                            name,
                            status,
                            conclusion: None,
                            details_url: target_url,
                            summary: description,
                            actions_target: None,
                        });
                    }
                    _ => is_complete = false,
                }
            }
        }
        require_head(pull, head)?;
        Ok(CheckContexts {
            runs,
            statuses,
            is_complete,
        })
    }

    pub fn workflow_metadata(
        &self,
        bytes: &[u8],
    ) -> Result<BTreeMap<i64, WorkflowMetadata>, DetailError> {
        let response = self.parse(bytes)?;
        optional(&response, "total_count", swift_integer)?;
        required(&response, "workflow_runs", Value::as_array)?
            .iter()
            .map(|run| {
                optional(run, "node_id", Value::as_str)?;
                self.date(run, "created_at")?;
                self.date(run, "updated_at")?;
                self.date(run, "run_started_at")?;
                let id = required(run, "id", swift_integer)?;
                Ok((
                    id,
                    WorkflowMetadata {
                        name: text(run, "name")?,
                        status: text(run, "status")?,
                        conclusion: text(run, "conclusion")?,
                        url: self.url(run, "html_url")?,
                    },
                ))
            })
            .collect()
    }

    pub fn jobs(&self, bytes: &[u8]) -> Result<JobPage, DetailError> {
        let response = self.parse(bytes)?;
        let total_count = optional(&response, "total_count", swift_integer)?;
        let jobs = required(&response, "jobs", Value::as_array)?
            .iter()
            .map(|job| self.job(job))
            .collect::<Result<_, _>>()?;
        Ok(JobPage { total_count, jobs })
    }

    fn job(&self, job: &Value) -> Result<WorkflowJob, DetailError> {
        let details_url = self.url(job, "html_url")?;
        let steps = optional(job, "steps", Value::as_array)?
            .unwrap_or_default()
            .iter()
            .map(|step| self.step(step, details_url.as_deref()))
            .collect::<Result<_, _>>()?;
        Ok(WorkflowJob {
            id: required(job, "id", swift_integer)?,
            name: required(job, "name", Value::as_str)?.to_owned(),
            status: required(job, "status", Value::as_str)?.to_owned(),
            conclusion: text(job, "conclusion")?,
            details_url,
            created_at: self.date(job, "created_at")?,
            started_at: self.date(job, "started_at")?,
            completed_at: self.date(job, "completed_at")?,
            steps,
        })
    }

    fn step(&self, step: &Value, job_url: Option<&str>) -> Result<WorkflowStep, DetailError> {
        let number = required(step, "number", swift_integer)?;
        let details_url = job_url.and_then(|url| {
            if number <= 0 {
                Some(url.to_owned())
            } else {
                self.fields.url(&format!("{url}#step:{number}:1"))
            }
        });
        Ok(WorkflowStep {
            number,
            name: required(step, "name", Value::as_str)?.to_owned(),
            status: required(step, "status", Value::as_str)?.to_owned(),
            conclusion: text(step, "conclusion")?,
            started_at: self.date(step, "started_at")?,
            completed_at: self.date(step, "completed_at")?,
            details_url,
        })
    }

    fn comment(
        &self,
        node: &Value,
        path: Option<&str>,
    ) -> Result<Option<ReviewComment>, DetailError> {
        if node.as_object().is_none() {
            return Err(DetailError::InvalidResponse("comment"));
        }
        let url = self.url(node, "url")?;
        let body = text(node, "bodyText")?;
        let created_at = self.date(node, "createdAt")?;
        let (login, avatar) = match optional(node, "author", object)? {
            Some(author) => (text(author, "login")?, self.url(author, "avatarUrl")?),
            None => (None, None),
        };
        Ok(match (url, login, body, path) {
            (Some(url), Some(author_login), Some(body), Some(file)) if !body.trim().is_empty() => {
                Some(ReviewComment {
                    url,
                    author_login,
                    body,
                    file: file.to_owned(),
                    author_avatar_url: avatar,
                    created_at,
                })
            }
            _ => None,
        })
    }

    fn app<'a>(&self, app: Option<&'a Value>) -> Result<App<'a>, DetailError> {
        let Some(app) = app else {
            return Ok(App::default());
        };
        Ok(App {
            name: text(app, "name")?,
            slug: optional(app, "slug", Value::as_str)?,
        })
    }

    pub(super) fn parse(&self, bytes: &[u8]) -> Result<Value, DetailError> {
        let value = json::parse(bytes, self.max_bytes).map_err(DetailError::Json)?;
        if value.as_object().is_none() {
            return Err(DetailError::InvalidResponse("response object"));
        }
        Ok(value)
    }

    pub(super) fn url(
        &self,
        node: &Value,
        key: &'static str,
    ) -> Result<Option<String>, DetailError> {
        optional(node, key, Value::as_str)?
            .map(|value| {
                self.fields
                    .url(value)
                    .ok_or(DetailError::InvalidResponse(key))
            })
            .transpose()
    }

    pub(super) fn date(
        &self,
        node: &Value,
        key: &'static str,
    ) -> Result<Option<SystemTime>, DetailError> {
        optional(node, key, Value::as_str)?
            .map(|value| {
                self.fields
                    .date(value)
                    .ok_or(DetailError::InvalidResponse(key))
            })
            .transpose()
    }
}

#[derive(Default)]
struct App<'a> {
    name: Option<String>,
    slug: Option<&'a str>,
}

pub(super) fn pull_request(response: &Value) -> Result<&Value, DetailError> {
    let mut messages = Vec::new();
    for error in optional(response, "errors", Value::as_array)?.unwrap_or_default() {
        let message = required(error, "message", Value::as_str)?.trim();
        if !message.is_empty() {
            messages.push(message.to_owned());
        }
    }
    if !messages.is_empty() {
        return Err(DetailError::GraphQlRejected(messages));
    }
    let data = required(response, "data", object)?;
    let repo = optional(data, "repository", object)?.ok_or(DetailError::MissingPullRequest)?;
    optional(repo, "pullRequest", object)?.ok_or(DetailError::MissingPullRequest)
}

pub(super) fn require_head(pull: &Value, head: &str) -> Result<(), DetailError> {
    if optional(pull, "headRefOid", Value::as_str)?
        .is_some_and(|returned| returned.eq_ignore_ascii_case(head))
    {
        Ok(())
    } else {
        Err(DetailError::ChangedHead)
    }
}

pub(super) fn object(value: &Value) -> Option<&Value> {
    value.as_object().map(|_| value)
}

pub(super) fn text(node: &Value, key: &'static str) -> Result<Option<String>, DetailError> {
    Ok(optional(node, key, Value::as_str)?.map(str::to_owned))
}

pub(super) fn required<'a, T>(
    node: &'a Value,
    key: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<T, DetailError> {
    node.get(key)
        .and_then(decode)
        .ok_or(DetailError::InvalidResponse(key))
}

pub(super) fn optional<'a, T>(
    node: &'a Value,
    key: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, DetailError> {
    node.get(key)
        .filter(|value| !value.is_null())
        .map(|value| decode(value).ok_or(DetailError::InvalidResponse(key)))
        .transpose()
}
