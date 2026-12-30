//! The reply shapes. They port what the Swift models change when they decode GitHub's JSON and
//! encode it again. Fields that no Swift model declares stay, and the UI ignores them.

use crate::dashboard::{date, parse_instant};
use serde_json::{Map, Value, json};
use uuid::Uuid;

const INVALID: &str = "invalidMessage";
/// The keys of `Date` properties in the viewer models.
const DATES: [&str; 3] = ["createdAt", "lastEditedAt", "dueOn"];

/// `PRConnection` drops the nodes that GitHub withholds, and `Date` is a number.
pub(crate) fn normalize(value: &mut Value) -> Result<(), &'static str> {
    match value {
        Value::Array(items) => items.iter_mut().try_for_each(normalize),
        Value::Object(fields) => {
            if fields.contains_key("pageInfo")
                && let Some(Value::Array(nodes)) = fields.get_mut("nodes")
            {
                nodes.retain(|node| {
                    !node.is_null() && node.as_object().is_none_or(|node| !node.is_empty())
                });
            }
            for (key, field) in fields.iter_mut() {
                match field {
                    Value::String(text) if DATES.contains(&key.as_str()) => {
                        *field = date(parse_instant(text).ok_or(INVALID)?);
                    }
                    field => normalize(field)?,
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// The first value of `names` that is there and not null.
fn first<'a>(fields: &'a Value, names: &[&str]) -> Option<&'a Value> {
    names
        .iter()
        .map(|name| &fields[*name])
        .find(|v| !v.is_null())
}

fn keep(entry: &mut Map<String, Value>, name: &str, value: Option<&Value>) {
    if let Some(value) = value.filter(|value| !value.is_null()) {
        entry.insert(name.into(), value.clone());
    }
}

/// `PRActivity`: one shape for comments, reviews, commits and events. Call before `normalize`.
pub(crate) fn activity(timeline: &mut Value) -> Result<(), &'static str> {
    let nodes = timeline["nodes"].as_array_mut().ok_or(INVALID)?;
    nodes.retain(|node| !node.is_null() && node.as_object().is_none_or(|node| !node.is_empty()));
    for node in nodes {
        let mut entry = Map::new();
        keep(&mut entry, "__typename", Some(&node["__typename"]));
        keep(&mut entry, "bodyHTML", Some(&node["bodyHTML"]));
        let commit = &node["commit"];
        if commit.is_object() {
            keep(&mut entry, "id", Some(&commit["oid"]));
            keep(&mut entry, "body", Some(&commit["messageHeadline"]));
            keep(&mut entry, "createdAt", Some(&commit["committedDate"]));
            keep(&mut entry, "url", Some(&commit["url"]));
            let author = &commit["author"];
            if author["user"].is_object() {
                keep(&mut entry, "author", Some(&author["user"]));
            } else if author["name"].is_string() {
                let mut actor = Map::new();
                keep(&mut actor, "login", Some(&author["name"]));
                keep(&mut actor, "avatarUrl", Some(&author["avatarUrl"]));
                entry.insert("author".into(), actor.into());
            }
        } else {
            keep(&mut entry, "id", Some(&node["id"]));
            let body = first(node, &["body"]).cloned();
            entry.insert("body".into(), body.unwrap_or_else(|| "".into()));
            keep(
                &mut entry,
                "createdAt",
                first(node, &["submittedAt", "createdAt"]),
            );
            keep(&mut entry, "url", Some(&node["url"]));
            keep(&mut entry, "author", first(node, &["author", "actor"]));
        }
        for name in [
            "state",
            "comments",
            "viewerDidAuthor",
            "viewerCanDelete",
            "viewerCanUpdate",
            "lastEditedAt",
            "viewerCanReact",
            "reactionGroups",
        ] {
            keep(&mut entry, name, Some(&node[name]));
        }
        for (name, commit) in [("before", "beforeCommit"), ("after", "afterCommit")] {
            let oid = &node[commit]["oid"];
            keep(
                &mut entry,
                name,
                Some(if oid.is_null() { &node[name] } else { oid }),
            );
        }
        let required = ["__typename", "id", "body", "createdAt"];
        if !required.iter().all(|name| entry.contains_key(*name)) {
            return Err(INVALID);
        }
        *node = entry.into();
    }
    Ok(())
}

/// `PRReviewRequest`: GitHub names the fields of a team apart, to keep their nullability.
pub(crate) fn review_requests(pull_request: &mut Value) -> Result<(), &'static str> {
    let nodes = pull_request
        .pointer_mut("/reviewRequests/nodes")
        .and_then(Value::as_array_mut)
        .ok_or(INVALID)?;
    for node in nodes {
        let Some(team) = node
            .get_mut("requestedReviewer")
            .and_then(Value::as_object_mut)
        else {
            continue;
        };
        for (alias, name) in [("teamName", "name"), ("teamAvatarUrl", "avatarUrl")] {
            if let Some(value) = team.remove(alias).filter(|value| !value.is_null()) {
                team.insert(name.into(), value);
            }
        }
    }
    Ok(())
}

/// `PRCheck`: a check run or a status context.
fn check(node: &Value) -> Result<Value, &'static str> {
    let mut check = Map::new();
    keep(&mut check, "name", first(node, &["name", "context"]));
    let status = first(node, &["status"]).cloned();
    check.insert(
        "status".into(),
        status.unwrap_or_else(|| "COMPLETED".into()),
    );
    keep(
        &mut check,
        "conclusion",
        first(node, &["conclusion", "state"]),
    );
    keep(
        &mut check,
        "detailsUrl",
        first(node, &["detailsUrl", "targetUrl"]),
    );
    keep(&mut check, "id", Some(&node["id"]));
    keep(&mut check, "checkSuite", Some(&node["checkSuite"]));
    match check.contains_key("name") {
        true => Ok(check.into()),
        false => Err(INVALID),
    }
}

/// `PRCheckPage`: the rollup of the head commit, or an empty page.
pub(crate) fn checks(pull_request: &mut Value) -> Result<Map<String, Value>, &'static str> {
    let nodes = pull_request["commits"]["nodes"].as_array().ok_or(INVALID)?;
    let rollup = nodes
        .first()
        .map(|node| &node["commit"]["statusCheckRollup"]);
    let mut page = Map::new();
    keep(&mut page, "headRefOid", Some(&pull_request["headRefOid"]));
    let mut rows = json!({"nodes": [], "pageInfo": {"hasNextPage": false}});
    if let Some(rollup) = rollup.filter(|rollup| !rollup.is_null()) {
        keep(&mut page, "rollupState", Some(&rollup["state"]));
        rows = rollup["contexts"].clone();
        normalize(&mut rows)?;
        let nodes = rows.get_mut("nodes").and_then(Value::as_array_mut);
        for row in nodes.ok_or(INVALID)? {
            *row = check(row)?;
        }
    }
    page.insert("checks".into(), rows);
    Ok(page)
}

/// What an Actions read names later: `BackendXPCReference` of the checks head.
pub(crate) struct Issuer {
    pub(crate) incarnation: Uuid,
    pub(crate) account: Uuid,
    pub(crate) configuration: Uuid,
    pub(crate) epoch: u64,
    pub(crate) address: Value,
}

impl Issuer {
    pub(crate) fn reference(&self, id: Uuid, head: &str) -> Value {
        json!({
            "incarnation": self.incarnation,
            "generation": {"account": self.account, "configuration": self.configuration, "epoch": self.epoch},
            "scope": {"pullRequest": {"_0": self.address}},
            "id": id,
            "address": self.address,
            "head": head.to_lowercase(),
        })
    }
}
