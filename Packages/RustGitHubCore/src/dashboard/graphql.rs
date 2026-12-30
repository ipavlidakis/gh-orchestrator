mod fields;

use super::catalog::{CatalogError, DashboardCatalog};
use super::listing::ListingError;
use super::projection::MAX_PAGE_ROWS;
use super::results::{
    AccessKind, CheckTally, DashboardLabel, DashboardRefresh, PageError, PullRequestNode,
    SearchAccess, SearchNode, SearchPage, SearchRollup,
};
use crate::json::{self, Value, swift_integer as integer};
use fields::{valid_date, valid_url};
use std::collections::{BTreeMap, BTreeSet};

/// Failure to accept a raw successful HTTP response as the next dashboard page.
#[derive(Debug, Eq, PartialEq)]
pub enum GraphQlListingError {
    /// The listing is no longer admitted by this catalog.
    Catalog(CatalogError),
    /// The UTF-8 bytes failed the shared bounded JSON decoder.
    Json(json::Error),
    /// A known GraphQL field or envelope shape failed to decode.
    InvalidResponse(&'static str),
    /// The server supplied errors outside the permitted partial access paths.
    Rejected(Vec<String>),
    /// GitHub reported more results than a category can list.
    SearchCap(i64),
    /// Typed page validation failed.
    Page(PageError),
}

use GraphQlListingError::{InvalidResponse, Page};

impl DashboardCatalog {
    /// Decode a response admitted by the read coordinator and stage its rows.
    /// The caller checks the pinned credential lease and correlates the
    /// completion to one outstanding request before invoking this method.
    /// Pass the transport's maximum response size as `max_bytes`.
    pub fn accept_graphql_page(
        &self,
        refresh: &mut DashboardRefresh,
        bytes: &[u8],
        max_bytes: usize,
    ) -> Result<(), GraphQlListingError> {
        if let Err(error) = self.check_refresh(&refresh.scope) {
            refresh.invalidate();
            return Err(GraphQlListingError::Catalog(error));
        }
        if !refresh.is_awaiting_page() {
            return Err(Page(PageError::Paging(ListingError::Finished)));
        }
        let result = map_response(refresh, bytes, max_bytes);
        if result.is_err() {
            refresh.invalidate();
        }
        result
    }
}

fn map_response(
    refresh: &mut DashboardRefresh,
    bytes: &[u8],
    max_bytes: usize,
) -> Result<(), GraphQlListingError> {
    let envelope = json::parse(bytes, max_bytes).map_err(GraphQlListingError::Json)?;
    let envelope = object(&envelope).ok_or(InvalidResponse("GraphQL response envelope"))?;
    let errors = optional(envelope, "errors", Value::as_array)?.unwrap_or_default();
    let mut access = Vec::new();
    let mut rejected = Vec::new();
    let mut withheld_repositories = BTreeSet::new();
    for error in errors {
        let error = object(error).ok_or(InvalidResponse("GraphQL error"))?;
        let message = required(error, "message", Value::as_str)?.trim();
        if message.is_empty() {
            continue;
        }
        if let Some((index, kind, repository_denied)) = access_path(error) {
            access.push(SearchAccess {
                index,
                kind,
                message,
            });
            if repository_denied {
                withheld_repositories.insert(index);
            }
        } else {
            rejected.push(message.to_owned());
        }
    }
    if !rejected.is_empty() {
        return Err(GraphQlListingError::Rejected(rejected));
    }

    let Some(data) = optional(envelope, "data", object)? else {
        return if access.is_empty() {
            Err(InvalidResponse(
                "The GraphQL response did not include a data payload.",
            ))
        } else {
            Err(GraphQlListingError::Rejected(
                access
                    .into_iter()
                    .map(|error| error.message.into())
                    .collect(),
            ))
        };
    };
    let search = required(data, "search", object)?;
    let issue_count = required(search, "issueCount", integer)?;
    let info = required(search, "pageInfo", object)?;
    let has_next_page = required(info, "hasNextPage", Value::as_bool)?;
    let end_cursor = optional(info, "endCursor", Value::as_str)?;
    let nodes = required(search, "nodes", Value::as_array)?;
    if nodes.len() > MAX_PAGE_ROWS {
        return Err(Page(PageError::Bounds));
    }
    let nodes = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| {
            // A denied repository can leave a partially populated PR object. Treat
            // its row as withheld before decoding any of that object's fields.
            if withheld_repositories.contains(&(index as i64)) {
                Ok(SearchNode::Null)
            } else {
                search_node(node)
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let page = SearchPage {
        issue_count,
        has_next_page,
        end_cursor,
        nodes: &nodes,
        access: &access,
    };
    refresh.accept_page(page).map_err(|error| match error {
        PageError::Paging(ListingError::SearchCap) => GraphQlListingError::SearchCap(issue_count),
        _ => Page(error),
    })
}

type Object = BTreeMap<String, Value>;

fn object(value: &Value) -> Option<&Object> {
    value.as_object()
}

fn required<'a, T>(
    fields: &'a Object,
    key: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<T, GraphQlListingError> {
    fields.get(key).and_then(decode).ok_or(InvalidResponse(key))
}

fn optional<'a, T>(
    fields: &'a Object,
    key: &'static str,
    decode: impl FnOnce(&'a Value) -> Option<T>,
) -> Result<Option<T>, GraphQlListingError> {
    match fields.get(key) {
        None => Ok(None),
        Some(value) if value.is_null() => Ok(None),
        Some(value) => decode(value).map(Some).ok_or(InvalidResponse(key)),
    }
}

fn access_path(error: &Object) -> Option<(i64, AccessKind, bool)> {
    let path = error.get("path")?.as_array()?;
    let [root, nodes, index, tail @ ..] = path else {
        return None;
    };
    if root.as_str() != Some("search") || nodes.as_str() != Some("nodes") {
        return None;
    }
    let index = integer(index)?;
    // Swift ignores the whole path when any segment is not a string or integer.
    if !tail
        .iter()
        .all(|segment| segment.as_str().is_some() || integer(segment).is_some())
    {
        return None;
    }
    let forbidden = error.get("type").and_then(Value::as_str) == Some("FORBIDDEN")
        || error
            .get("extensions")
            .and_then(object)
            .and_then(|extensions| extensions.get("type"))
            .and_then(Value::as_str)
            == Some("FORBIDDEN");
    let (kind, repository_denied) = match tail {
        [] if forbidden => (AccessKind::DeniedRow, false),
        [field, ..] => match field.as_str()? {
            "repository" if forbidden => (AccessKind::DeniedRow, true),
            "headRefOid" => (AccessKind::Head, false),
            "commits" => (AccessKind::Checks, false),
            _ => return None,
        },
        _ => return None,
    };
    Some((index, kind, repository_denied))
}

fn search_node(value: &Value) -> Result<SearchNode<'_>, GraphQlListingError> {
    if value.is_null() {
        return Ok(SearchNode::Null);
    }
    let fields = object(value).ok_or(InvalidResponse("search node"))?;
    let typename = required(fields, "__typename", Value::as_str)?;
    let repository = optional(fields, "repository", object)?
        .map(|fields| required(fields, "nameWithOwner", Value::as_str))
        .transpose()?;
    let author = optional(fields, "author", object)?
        .map(|fields| optional(fields, "login", Value::as_str))
        .transpose()?
        .flatten();
    let LastCommit {
        oid: commit,
        rollup,
        tally,
    } = last_commit(fields)?;
    let row = PullRequestNode {
        repository,
        number: optional(fields, "number", integer)?,
        title: optional(fields, "title", Value::as_str)?,
        author,
        url: optional(fields, "url", |value| {
            value.as_str().filter(|url| valid_url(url))
        })?,
        is_draft: optional(fields, "isDraft", Value::as_bool)?,
        created_at: optional(fields, "createdAt", |value| {
            value.as_str().filter(|date| valid_date(date))
        })?,
        updated_at: optional(fields, "updatedAt", |value| {
            value.as_str().filter(|date| valid_date(date))
        })?,
        review_decision: optional(fields, "reviewDecision", Value::as_str)?,
        mergeable: optional(fields, "mergeable", Value::as_str)?,
        head: optional(fields, "headRefOid", Value::as_str)?,
        commit,
        rollup,
        tally,
        comments: optional(fields, "totalCommentsCount", integer)?
            .unwrap_or_default()
            .max(0),
        labels: labels(fields)?,
    };
    Ok(if typename == "PullRequest" {
        SearchNode::PullRequest(row)
    } else {
        SearchNode::Other
    })
}

fn labels(fields: &Object) -> Result<Vec<DashboardLabel>, GraphQlListingError> {
    let Some(connection) = optional(fields, "labels", object)? else {
        return Ok(Vec::new());
    };
    optional(connection, "nodes", Value::as_array)?
        .unwrap_or_default()
        .iter()
        .filter_map(object)
        .map(|label| {
            let color = required(label, "color", Value::as_str)?;
            Ok(DashboardLabel {
                name: required(label, "name", Value::as_str)?.into(),
                color: u32::from_str_radix(color, 16)
                    .ok()
                    .filter(|_| color.len() == 6)
                    .ok_or(InvalidResponse("color"))?,
            })
        })
        .collect()
}

#[derive(Default)]
struct LastCommit<'a> {
    oid: Option<&'a str>,
    rollup: SearchRollup<'a>,
    tally: Option<CheckTally>,
}

fn last_commit(fields: &Object) -> Result<LastCommit<'_>, GraphQlListingError> {
    let mut last = LastCommit::default();
    if let Some(fields) = optional(fields, "commits", object)? {
        // Decode every element first, as Swift does, and then use the last position.
        for node in optional(fields, "nodes", Value::as_array)?.unwrap_or_default() {
            last = commit_node(node)?;
        }
    }
    Ok(last)
}

fn commit_node(node: &Value) -> Result<LastCommit<'_>, GraphQlListingError> {
    if node.is_null() {
        return Ok(LastCommit::default());
    }
    let node = object(node).ok_or(InvalidResponse("commit node"))?;
    let Some(commit) = optional(node, "commit", object)? else {
        return Ok(LastCommit::default());
    };
    let oid = optional(commit, "oid", Value::as_str)?;
    let (rollup, tally) = match commit.get("statusCheckRollup") {
        None => (SearchRollup::Unavailable, None),
        Some(value) if value.is_null() => (SearchRollup::Absent, None),
        Some(value) => {
            let fields = object(value).ok_or(InvalidResponse("statusCheckRollup"))?;
            let state = optional(fields, "state", Value::as_str)?
                .map_or(SearchRollup::Unavailable, SearchRollup::Reported);
            (
                state,
                optional(fields, "contexts", object)?
                    .map(tally)
                    .transpose()?,
            )
        }
    };
    Ok(LastCommit { oid, rollup, tally })
}

/// Counts checks as GitHub's pull request list does: skipped and neutral runs pass.
fn tally(contexts: &Object) -> Result<CheckTally, GraphQlListingError> {
    let count = |fields, key| Ok(optional(fields, key, integer)?.unwrap_or_default().max(0));
    let mut passed = 0_i64;
    for key in ["checkRunCountsByState", "statusContextCountsByState"] {
        for entry in optional(contexts, key, Value::as_array)?.unwrap_or_default() {
            let entry = object(entry).ok_or(InvalidResponse(key))?;
            if matches!(
                required(entry, "state", Value::as_str)?,
                "SUCCESS" | "NEUTRAL" | "SKIPPED"
            ) {
                passed = passed.saturating_add(count(entry, "count")?);
            }
        }
    }
    let total =
        count(contexts, "checkRunCount")?.saturating_add(count(contexts, "statusContextCount")?);
    Ok(CheckTally {
        passed: passed.min(total),
        total,
    })
}
