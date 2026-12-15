use super::{ResponseFields, Signal};
use crate::dashboard::Review;
use crate::json::{self, Value, swift_integer};
use crate::notifications::{Comment, Job, PullRequest, Workflow};
use std::collections::BTreeSet;

pub(super) struct Decoder<'a, F> {
    pub fields: &'a F,
    pub maximum_bytes: usize,
}

#[derive(Debug)]
pub(super) enum Failure {
    Invalid,
    Denied,
    Read,
}

pub(super) struct ListingPage {
    pub archived: bool,
    pub rows: Option<Page<Row>>,
    pub incomplete: BTreeSet<Signal>,
}

pub(super) struct Page<T> {
    pub total: usize,
    pub nodes: Option<Vec<Option<T>>>,
    pub has_next: bool,
    pub cursor: Option<String>,
}

pub(super) struct Row {
    pub pull_request: PullRequest,
    pub review_returned: bool,
    pub threads: Option<Page<Thread>>,
    pub discovery: Discovery,
}

pub(super) struct Discovery {
    pub head: Option<String>,
    pub commit: Option<Commit>,
}

pub(super) struct Commit {
    pub oid: String,
    pub suites: Option<Page<Suite>>,
}

pub(super) struct Suite {
    pub id: String,
    pub run: Option<AssociatedRun>,
}

pub(super) struct AssociatedRun {
    pub resource_path: String,
    pub workflow_name: String,
}

pub(super) struct JobsPage {
    pub total: usize,
    pub jobs: Vec<Job>,
}

pub(super) struct Thread {
    pub id: String,
    pub path: String,
    pub active: bool,
    pub comments: Option<Page<WireComment>>,
}

pub(super) struct WireComment {
    pub url: String,
    body: String,
    author: Option<String>,
}

impl WireComment {
    pub fn map(self, path: &str) -> Option<Comment> {
        let author_login = self.author?;
        if self.body.trim().is_empty() {
            return None;
        }
        Some(Comment {
            url: self.url,
            author_login,
            body: self.body,
            file: path.to_owned(),
        })
    }
}

impl<F: ResponseFields> Decoder<'_, F> {
    pub fn listing(&self, bytes: &[u8]) -> Result<ListingPage, Failure> {
        let envelope = self.parse(bytes)?;
        let mut incomplete = BTreeSet::new();
        let mut denied = false;
        for error in errors(&envelope)? {
            if required(error, "message", Value::as_str)?.trim().is_empty() {
                continue;
            }
            let path = required(error, "path", Value::as_array)?;
            match path {
                [repository]
                    if field(repository, "repository")
                        && matches!(
                            error.get("type").and_then(Value::as_str),
                            Some("FORBIDDEN" | "NOT_FOUND")
                        ) =>
                {
                    denied = true
                }
                [repository, pulls, nodes, index, failing, tail @ ..]
                    if field(repository, "repository")
                        && field(pulls, "pullRequests")
                        && field(nodes, "nodes")
                        && swift_integer(index).is_some()
                        && tail.iter().all(valid_path_component) =>
                {
                    match failing.as_str() {
                        Some("reviewDecision") => {
                            incomplete.insert(Signal::Reviews);
                        }
                        Some("reviewThreads") => {
                            incomplete.insert(Signal::UnresolvedComments);
                        }
                        Some("headRefOid" | "commits") => {
                            incomplete.insert(Signal::WorkflowRuns);
                            incomplete.insert(Signal::WorkflowJobs);
                        }
                        _ => return Err(Failure::Invalid),
                    }
                }
                _ => return Err(Failure::Invalid),
            }
        }
        let data = required(&envelope, "data", object)?;
        if denied {
            return Err(Failure::Denied);
        }
        let repository = required(data, "repository", object)?;
        let archived = required(repository, "isArchived", Value::as_bool)?;
        let rows = optional(repository, "pullRequests", object)?
            .map(|connection| page(connection, |row| self.row(row)))
            .transpose()?;
        if rows
            .as_ref()
            .and_then(|page| page.nodes.as_ref())
            .is_some_and(|nodes| nodes.iter().flatten().any(|row| !row.review_returned))
        {
            incomplete.insert(Signal::Reviews);
        }
        Ok(ListingPage {
            archived,
            rows,
            incomplete,
        })
    }

    pub fn threads(&self, bytes: &[u8]) -> Result<Page<Thread>, Failure> {
        let envelope = self.parse(bytes)?;
        let pull_request = pull_request(&envelope)?;
        page(required(pull_request, "reviewThreads", object)?, |thread| {
            self.thread(thread)
        })
    }

    pub fn suites(&self, bytes: &[u8], head: &str) -> Result<Page<Suite>, Failure> {
        let envelope = self.parse(bytes)?;
        let discovery = self.discovery(pull_request(&envelope)?)?;
        discovery
            .commit
            .filter(|commit| discovery.head.as_deref() == Some(head) && commit.oid == head)
            .and_then(|commit| commit.suites)
            .ok_or(Failure::Invalid)
    }

    pub fn workflow(&self, bytes: &[u8], id: i64, name: &str) -> Result<Workflow, Failure> {
        let run = self.parse(bytes)?;
        let attempt = required(&run, "run_attempt", swift_integer)?;
        let status = required(&run, "status", Value::as_str)?;
        if required(&run, "id", swift_integer)? != id || attempt <= 0 || status.is_empty() {
            return Err(Failure::Invalid);
        }
        Ok(Workflow {
            id,
            attempt,
            name: name.to_owned(),
            completed: status.eq_ignore_ascii_case("completed"),
            conclusion: optional(&run, "conclusion", Value::as_str)?.map(str::to_owned),
            details_url: self.optional_url(&run, "html_url")?,
            jobs: Vec::new(),
        })
    }

    pub fn jobs(&self, bytes: &[u8]) -> Result<JobsPage, Failure> {
        let response = self.parse(bytes)?;
        let total = usize::try_from(required(&response, "total_count", swift_integer)?)
            .map_err(|_| Failure::Invalid)?;
        let jobs = required(&response, "jobs", Value::as_array)?
            .iter()
            .map(|job| self.job(job))
            .collect::<Result<_, _>>()?;
        Ok(JobsPage { total, jobs })
    }

    pub fn replies(
        &self,
        bytes: &[u8],
        id: &str,
        path: &str,
    ) -> Result<Page<WireComment>, Failure> {
        let envelope = self.parse(bytes)?;
        let data = data_without_errors(&envelope)?;
        let thread = self.thread(required(data, "node", object)?)?;
        if thread.id != id || thread.path != path || !thread.active {
            return Err(Failure::Invalid);
        }
        thread.comments.ok_or(Failure::Invalid)
    }

    fn parse(&self, bytes: &[u8]) -> Result<Value, Failure> {
        json::parse(bytes, self.maximum_bytes).map_err(|_| Failure::Invalid)
    }

    fn row(&self, row: &Value) -> Result<Row, Failure> {
        let number = required(row, "number", swift_integer)?;
        let decision = optional(row, "reviewDecision", Value::as_str)?;
        let review = match decision {
            Some("APPROVED") => Review::Approved,
            Some("CHANGES_REQUESTED") => Review::ChangesRequested,
            Some("REVIEW_REQUIRED") => Review::Required,
            _ => Review::None,
        };
        let threads = optional(row, "reviewThreads", object)?
            .map(|connection| page(connection, |thread| self.thread(thread)))
            .transpose()?;
        let author = author(row)?;
        Ok(Row {
            pull_request: PullRequest {
                number,
                title: required(row, "title", Value::as_str)?.to_owned(),
                url: self.url(row)?,
                author_login: author,
                review,
                ..PullRequest::default()
            },
            review_returned: row.get("reviewDecision").is_some(),
            threads,
            discovery: self.discovery(row)?,
        })
    }

    fn discovery(&self, row: &Value) -> Result<Discovery, Failure> {
        let head = optional(row, "headRefOid", Value::as_str)?.map(str::to_owned);
        let mut commit = None;
        if let Some(commits) = optional(row, "commits", object)?
            && let Some(nodes) = optional(commits, "nodes", Value::as_array)?
        {
            for node in nodes {
                commit = if node.is_null() {
                    None
                } else {
                    let value = required(node, "commit", object)?;
                    Some(Commit {
                        oid: required(value, "oid", Value::as_str)?.to_owned(),
                        suites: optional(value, "checkSuites", object)?
                            .map(|connection| page(connection, |suite| self.suite(suite)))
                            .transpose()?,
                    })
                };
            }
        }
        Ok(Discovery { head, commit })
    }

    fn suite(&self, suite: &Value) -> Result<Suite, Failure> {
        let run = optional(suite, "workflowRun", object)?
            .map(|run| -> Result<_, Failure> {
                let workflow = required(run, "workflow", object)?;
                Ok(AssociatedRun {
                    resource_path: required(run, "resourcePath", Value::as_str)?.to_owned(),
                    workflow_name: self.fields.canonical_name(required(
                        workflow,
                        "name",
                        Value::as_str,
                    )?),
                })
            })
            .transpose()?;
        Ok(Suite {
            id: required(suite, "id", Value::as_str)?.to_owned(),
            run,
        })
    }

    fn job(&self, job: &Value) -> Result<Job, Failure> {
        self.validate_dates(job, &["created_at", "started_at", "completed_at"])?;
        if let Some(steps) = optional(job, "steps", Value::as_array)? {
            for step in steps {
                required(step, "number", swift_integer)?;
                required(step, "name", Value::as_str)?;
                required(step, "status", Value::as_str)?;
                optional(step, "conclusion", Value::as_str)?;
                self.validate_dates(step, &["started_at", "completed_at"])?;
            }
        }
        Ok(Job {
            id: required(job, "id", swift_integer)?,
            name: self
                .fields
                .canonical_name(required(job, "name", Value::as_str)?),
            completed: required(job, "status", Value::as_str)?.eq_ignore_ascii_case("completed"),
            conclusion: optional(job, "conclusion", Value::as_str)?.map(str::to_owned),
            details_url: self.optional_url(job, "html_url")?,
        })
    }

    fn validate_dates(&self, value: &Value, keys: &[&str]) -> Result<(), Failure> {
        for key in keys {
            if optional(value, key, Value::as_str)?.is_some_and(|date| !self.fields.is_date(date)) {
                return Err(Failure::Invalid);
            }
        }
        Ok(())
    }

    fn optional_url(&self, value: &Value, key: &str) -> Result<Option<String>, Failure> {
        optional(value, key, Value::as_str)?
            .map(|url| self.fields.url(url).ok_or(Failure::Invalid))
            .transpose()
    }

    fn thread(&self, thread: &Value) -> Result<Thread, Failure> {
        let resolved = required(thread, "isResolved", Value::as_bool)?;
        let outdated = required(thread, "isOutdated", Value::as_bool)?;
        Ok(Thread {
            id: required(thread, "id", Value::as_str)?.to_owned(),
            path: required(thread, "path", Value::as_str)?.to_owned(),
            active: !resolved && !outdated,
            comments: optional(thread, "comments", object)?
                .map(|connection| page(connection, |comment| self.comment(comment)))
                .transpose()?,
        })
    }

    fn comment(&self, comment: &Value) -> Result<WireComment, Failure> {
        let date = required(comment, "createdAt", Value::as_str)?;
        if !self.fields.is_date(date) {
            return Err(Failure::Invalid);
        }
        Ok(WireComment {
            url: self.url(comment)?,
            body: required(comment, "bodyText", Value::as_str)?.to_owned(),
            author: author(comment)?,
        })
    }

    fn url(&self, value: &Value) -> Result<String, Failure> {
        self.fields
            .url(required(value, "url", Value::as_str)?)
            .ok_or(Failure::Invalid)
    }
}

fn page<T>(
    connection: &Value,
    decode: impl Fn(&Value) -> Result<T, Failure>,
) -> Result<Page<T>, Failure> {
    let total = usize::try_from(required(connection, "totalCount", swift_integer)?)
        .map_err(|_| Failure::Invalid)?;
    let info = required(connection, "pageInfo", object)?;
    let nodes = optional(connection, "nodes", Value::as_array)?
        .map(|nodes| {
            nodes
                .iter()
                .map(|node| {
                    if node.is_null() {
                        Ok(None)
                    } else {
                        decode(node).map(Some)
                    }
                })
                .collect()
        })
        .transpose()?;
    Ok(Page {
        total,
        nodes,
        has_next: required(info, "hasNextPage", Value::as_bool)?,
        cursor: optional(info, "endCursor", Value::as_str)?.map(str::to_owned),
    })
}

fn data_without_errors(envelope: &Value) -> Result<&Value, Failure> {
    for error in errors(envelope)? {
        if !required(error, "message", Value::as_str)?.trim().is_empty() {
            return Err(Failure::Invalid);
        }
    }
    required(envelope, "data", object)
}

fn pull_request(envelope: &Value) -> Result<&Value, Failure> {
    let data = data_without_errors(envelope)?;
    let repository = required(data, "repository", object)?;
    required(repository, "pullRequest", object)
}

fn errors(envelope: &Value) -> Result<&[Value], Failure> {
    Ok(optional(envelope, "errors", Value::as_array)?.unwrap_or_default())
}

fn valid_path_component(component: &Value) -> bool {
    component.as_str().is_some() || swift_integer(component).is_some()
}

fn field(component: &Value, expected: &str) -> bool {
    component.as_str() == Some(expected)
}

fn author(parent: &Value) -> Result<Option<String>, Failure> {
    optional(parent, "author", object)?
        .map(|author| required(author, "login", Value::as_str).map(str::to_owned))
        .transpose()
}

fn object(value: &Value) -> Option<&Value> {
    value.as_object().map(|_| value)
}

fn required<'a, T>(
    parent: &'a Value,
    key: &str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<T, Failure> {
    parent.get(key).and_then(decode).ok_or(Failure::Invalid)
}

fn optional<'a, T>(
    parent: &'a Value,
    key: &str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, Failure> {
    match parent.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => decode(value).map(Some).ok_or(Failure::Invalid),
    }
}
