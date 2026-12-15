use super::{ResponseFields, Signal};
use crate::dashboard::Review;
use crate::json::{self, Value, swift_integer};
use crate::notifications::{Comment, PullRequest};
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
        let data = data_without_errors(&envelope)?;
        let repository = required(data, "repository", object)?;
        let pull_request = required(repository, "pullRequest", object)?;
        page(required(pull_request, "reviewThreads", object)?, |thread| {
            self.thread(thread)
        })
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
        })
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
