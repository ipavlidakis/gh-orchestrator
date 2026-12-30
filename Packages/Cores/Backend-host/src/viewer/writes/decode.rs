//! The bridge replies of the viewer writes.

use super::{INVALID, METHODS, REACTIONS, STATES};
use crate::dashboard::date;
use crate::viewer::shape;
use serde_json::{Map, Value, json};

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn bytes(&mut self, count: usize) -> Result<&'a [u8], &'static str> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(INVALID)?;
        self.0 = rest;
        Ok(taken)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], &'static str> {
        self.bytes(N)?.try_into().map_err(|_| INVALID)
    }

    fn flag(&mut self) -> Result<bool, &'static str> {
        match self.take()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(INVALID),
        }
    }

    fn text(&mut self) -> Result<&'a str, &'static str> {
        let count = u32::from_be_bytes(self.take()?) as usize;
        std::str::from_utf8(self.bytes(count)?).map_err(|_| INVALID)
    }

    fn date(&mut self) -> Result<Value, &'static str> {
        let seconds = i64::from_be_bytes(self.take()?);
        let nanos = u32::from_be_bytes(self.take()?);
        Ok(date(seconds as f64 + f64::from(nanos) / 1e9))
    }

    /// A text that may be absent goes into the row only if it is there.
    fn optional(
        &mut self,
        row: &mut Map<String, Value>,
        name: &str,
        value: impl FnOnce(&mut Self) -> Result<Value, &'static str>,
    ) -> Result<(), &'static str> {
        if self.flag()? {
            row.insert(name.into(), value(self)?);
        }
        Ok(())
    }

    fn optional_text(
        &mut self,
        row: &mut Map<String, Value>,
        name: &str,
    ) -> Result<(), &'static str> {
        self.optional(row, name, |input| input.text().map(Value::from))
    }

    fn optional_flag(
        &mut self,
        row: &mut Map<String, Value>,
        name: &str,
    ) -> Result<(), &'static str> {
        match self.take()? {
            [0] => {}
            [flag @ (1 | 2)] => {
                row.insert(name.into(), (flag == 2).into());
            }
            _ => return Err(INVALID),
        }
        Ok(())
    }

    fn author(&mut self) -> Result<Value, &'static str> {
        let mut author = Map::new();
        author.insert("login".into(), self.text()?.into());
        self.optional_text(&mut author, "avatarUrl")?;
        self.optional_text(&mut author, "url")?;
        Ok(author.into())
    }

    /// The end that a comment and a review share.
    fn permissions(mut self, mut row: Map<String, Value>) -> Result<Value, &'static str> {
        for name in ["viewerDidAuthor", "viewerCanDelete", "viewerCanUpdate"] {
            self.optional_flag(&mut row, name)?;
        }
        self.optional(&mut row, "lastEditedAt", Input::date)?;
        self.optional_flag(&mut row, "viewerCanReact")?;
        self.optional(&mut row, "reactionGroups", Input::reactions)?;
        self.end(row)
    }

    /// No bytes may follow a row.
    fn end(&self, row: Map<String, Value>) -> Result<Value, &'static str> {
        match self.0.is_empty() {
            true => Ok(row.into()),
            false => Err(INVALID),
        }
    }

    fn auto_merge(&mut self) -> Result<Option<Value>, &'static str> {
        let [method] = self.take()?;
        let Some(index) = usize::from(method).checked_sub(1) else {
            return Ok(None);
        };
        let method = METHODS.get(index).ok_or(INVALID)?;
        Ok(Some(json!({"mergeMethod": method})))
    }

    fn reactions(&mut self) -> Result<Value, &'static str> {
        let [count] = self.take()?;
        let groups = (0..count).map(|_| {
            let [content] = self.take()?;
            let content = REACTIONS.get(usize::from(content)).ok_or(INVALID)?;
            let reacted = self.flag()?;
            let total = i64::from_be_bytes(self.take()?);
            Ok(json!({"content": content, "viewerHasReacted": reacted,
                "reactors": {"totalCount": total}}))
        });
        let groups: Result<Vec<Value>, &'static str> = groups.collect();
        Ok(groups?.into())
    }
}

/// A comment, as `PRComment` encodes it.
pub(super) fn comment(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    for name in ["id", "body"] {
        row.insert(name.into(), input.text()?.into());
    }
    input.optional_text(&mut row, "bodyHTML")?;
    row.insert("url".into(), input.text()?.into());
    row.insert("createdAt".into(), input.date()?);
    input.optional(&mut row, "author", Input::author)?;
    for name in ["pullRequestReview", "pullRequest"] {
        input.optional(&mut row, name, |input| Ok(json!({"id": input.text()?})))?;
    }
    input.permissions(row)
}

/// A review, as `PRActivity` encodes it.
pub(super) fn activity(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    for name in ["id", "__typename", "body"] {
        row.insert(name.into(), input.text()?.into());
    }
    for name in ["bodyHTML", "url"] {
        input.optional_text(&mut row, name)?;
    }
    row.insert("createdAt".into(), input.date()?);
    input.optional(&mut row, "author", Input::author)?;
    input.optional_text(&mut row, "state")?;
    input.optional(&mut row, "comments", |input| {
        Ok(json!({"totalCount": i64::from_be_bytes(input.take()?)}))
    })?;
    input.permissions(row)
}

/// The title or description that GitHub stored.
pub(super) fn text(names: &[&str], bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    for name in names {
        row.insert((*name).into(), input.text()?.into());
    }
    input.end(row)
}

pub(super) fn resolution(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    row.insert("id".into(), input.text()?.into());
    for name in ["isResolved", "viewerCanResolve", "viewerCanUnresolve"] {
        row.insert(name.into(), input.flag()?.into());
    }
    input.end(row)
}

pub(super) fn reaction(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    row.insert("id".into(), input.text()?.into());
    row.insert("viewerCanReact".into(), input.flag()?.into());
    row.insert("reactionGroups".into(), input.reactions()?);
    input.end(row)
}

pub(super) fn lifecycle(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    row.insert("id".into(), input.text()?.into());
    let [state] = input.take()?;
    let state = STATES.get(usize::from(state)).ok_or(INVALID)?;
    row.insert("state".into(), (*state).into());
    row.insert("isDraft".into(), input.flag()?.into());
    for name in [
        "isArchived",
        "locked",
        "viewerDidAuthor",
        "viewerCanClose",
        "viewerCanReopen",
    ] {
        input.optional_flag(&mut row, name)?;
    }
    input.optional(&mut row, "repository", |input| {
        let mut repository = Map::new();
        for name in [
            "mergeCommitAllowed",
            "squashMergeAllowed",
            "rebaseMergeAllowed",
            "autoMergeAllowed",
        ] {
            repository.insert(name.into(), input.flag()?.into());
        }
        input.optional_text(&mut repository, "viewerPermission")?;
        Ok(repository.into())
    })?;
    if let Some(request) = input.auto_merge()? {
        row.insert("autoMergeRequest".into(), request);
    }
    input.end(row)
}

/// The state after a merge. The auto-merge request is `null` when there is none.
pub(super) fn merge(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    for name in ["id", "state"] {
        row.insert(name.into(), input.text()?.into());
    }
    row.insert("autoMergeRequest".into(), input.auto_merge()?.into());
    input.end(row)
}

/// The review requests after a request for reviewers.
pub(super) fn reviewers(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut row = Map::new();
    row.insert("id".into(), input.text()?.into());
    let mut page = Map::new();
    page.insert("hasNextPage".into(), input.flag()?.into());
    input.optional_text(&mut page, "endCursor")?;
    let count = u32::from_be_bytes(input.take()?);
    let nodes = (0..count).map(|_| {
        let mut request = Map::new();
        request.insert("id".into(), input.text()?.into());
        match input.take()? {
            [0] => {}
            [1] => {
                request.insert("requestedReviewer".into(), json!({"__typename": "Team"}));
            }
            [2] => {
                let mut reviewer = Map::new();
                for name in ["id", "login"] {
                    reviewer.insert(name.into(), input.text()?.into());
                }
                for name in ["name", "avatarUrl", "url"] {
                    input.optional_text(&mut reviewer, name)?;
                }
                request.insert("requestedReviewer".into(), reviewer.into());
            }
            _ => return Err(INVALID),
        }
        Ok(Value::from(request))
    });
    // A count with no rows behind it fails on the first missing row.
    let nodes: Vec<Value> = nodes.collect::<Result<_, &'static str>>()?;
    row.insert(
        "reviewRequests".into(),
        json!({"nodes": nodes, "pageInfo": page}),
    );
    input.end(row)
}

/// GitHub's JSON of a metadata change, in the shape of the reads.
pub(super) fn json(requests: bool, bytes: &[u8]) -> Result<Value, &'static str> {
    let mut value: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    if !value.is_object() {
        return Err(INVALID);
    }
    if requests {
        shape::review_requests(&mut value)?;
    }
    shape::normalize(&mut value)?;
    Ok(value)
}
