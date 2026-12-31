//! The viewer wire codecs: the frontend command, the bridge input and the replies. They port
//! `RustBackendViewerFilesCodec` and `BackendXPCViewerPatchTransfers`.

pub(crate) mod actions;
pub(crate) mod shape;
pub(crate) mod writes;

use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use uuid::Uuid;

// `GH_BRIDGE_VIEWER_*`.
pub(crate) const CATALOG: u32 = 1;
pub(crate) const PATCH: u32 = 2;
const CHECKS: u32 = 4;
const SUMMARY: u32 = 5;
const LIFECYCLE_STATUS: u32 = 10;
const ACTIVITY: u32 = 6;
const THREADS: u32 = 7;
const REPLIES: u32 = 8;
const REVIEWERS: u32 = 9;
const FILE_VIEWED: u32 = 11;
const COMMENT: u32 = 12;
const LABELS: u32 = 14;
const MILESTONES: u32 = 15;
const REPOSITORY_PROJECTS: u32 = 16;
const OWNER_PROJECTS: u32 = 17;
const TEAMS: u32 = 18;
const PROJECT_ITEMS: u32 = 19;
const REVIEW_REQUESTS: u32 = 20;
const FILE_TEXT: u32 = 21;

/// `GH_BRIDGE_MAX_DASHBOARD_INPUT`.
const INPUT_LIMIT: usize = 8 * 1024;
const CHUNK: usize = 64 * 1024;
const PAGE_LIMIT: usize = 32 * 1024 * 1024;
const RETAINED_LIMIT: usize = 64 * 1024 * 1024;
const TRANSFERS: usize = 8;

/// The pull request of one scope.
#[derive(Clone)]
pub(crate) struct Address {
    pub(crate) owner: String,
    pub(crate) repository: String,
    pub(crate) number: u64,
}

impl PatchKey {
    /// A commit read, whose bytes from the bridge need no other form.
    pub(crate) fn is_commit(&self) -> bool {
        !self.0["commit"].is_null()
    }
}

impl Address {
    pub(crate) fn wire(&self) -> Value {
        json!({"owner": self.owner, "repository": self.repository, "number": self.number})
    }

    /// The end of the `BIND_ADDRESS` input.
    pub(crate) fn bytes(&self) -> Result<Vec<u8>, &'static str> {
        let mut bytes = Vec::new();
        for text in [&self.owner, &self.repository] {
            let length = u16::try_from(text.len()).map_err(|_| "capacityExceeded")?;
            bytes.extend(length.to_be_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.extend(self.number.to_be_bytes());
        Ok(bytes)
    }
}

/// The patch page of one transfer, as the frontend names it.
#[derive(PartialEq)]
pub(crate) struct PatchKey(Value);

/// The reply that a bridge read becomes.
pub(crate) enum Expected {
    Files,
    Patch(PatchKey),
    Summary,
    LifecycleStatus,
    FileText,
    Activity,
    Threads,
    Replies,
    Checks,
    ProjectItems,
    ReviewRequests,
    /// A page of candidates: the reply's name and where the connection is.
    Search {
        name: &'static str,
        connection: &'static str,
    },
    Comment,
    FileViewed,
    /// The address of the pull request.
    Actions(Value),
    JobLog,
    /// A retry, or the check whether an uncertain one happened.
    Write {
        command: Uuid,
        dashboard: bool,
        confirm: bool,
    },
    /// A write of this scope. Without a value, its reply only acknowledges.
    ViewerWrite {
        command: Uuid,
        reply: writes::Reply,
    },
    /// The check for what an uncertain write created.
    Confirm {
        review: bool,
    },
}

pub(crate) enum Request {
    /// The bridge command and the end of its input.
    Read(u32, Vec<u8>, Expected),
    /// A later chunk of a page that the host holds.
    Chunk(PatchKey, usize),
}

/// The read of `{"address":…,"operation":{name:{…}}}`, for the scope of `address` only.
pub(crate) fn request(address: &Address, read: &Value) -> Result<Request, &'static str> {
    if read["address"] != address.wire() {
        return Err("expiredReference");
    }
    let operation = read["operation"]
        .as_object()
        .filter(|cases| cases.len() == 1);
    let (name, fields) = operation
        .and_then(|cases| cases.iter().next())
        .ok_or("invalidMessage")?;
    match name.as_str() {
        "files" => Ok(Request::Read(CATALOG, cursor(fields)?, Expected::Files)),
        "checks" => Ok(Request::Read(CHECKS, cursor(fields)?, Expected::Checks)),
        "summary" => Ok(Request::Read(SUMMARY, Vec::new(), Expected::Summary)),
        "lifecycleStatus" => Ok(Request::Read(
            LIFECYCLE_STATUS,
            Vec::new(),
            Expected::LifecycleStatus,
        )),
        "activity" => Ok(Request::Read(ACTIVITY, cursor(fields)?, Expected::Activity)),
        "threads" => Ok(Request::Read(THREADS, cursor(fields)?, Expected::Threads)),
        "replies" => {
            let mut bytes = Vec::new();
            append(&mut bytes, &fields["threadID"])?;
            bytes.extend(cursor(fields)?);
            Ok(Request::Read(REPLIES, bytes, Expected::Replies))
        }
        "projectItems" => Ok(Request::Read(
            PROJECT_ITEMS,
            Vec::new(),
            Expected::ProjectItems,
        )),
        "reviewRequests" => Ok(Request::Read(
            REVIEW_REQUESTS,
            Vec::new(),
            Expected::ReviewRequests,
        )),
        "reviewers" => search(fields, REVIEWERS, "reviewers", "assignableUsers"),
        "labels" => search(fields, LABELS, "labels", "labels"),
        "milestones" => search(fields, MILESTONES, "milestones", "milestones"),
        "teams" => search(fields, TEAMS, "teams", "owner/teams"),
        "projects" => match fields["source"].as_str() {
            Some("repository") => search(fields, REPOSITORY_PROJECTS, "projects", "projectsV2"),
            Some("owner") => search(fields, OWNER_PROJECTS, "projects", "owner/projectsV2"),
            _ => Err("invalidMessage"),
        },
        "comment" => {
            let target = &fields["_0"];
            let mut bytes = vec![match target["kind"].as_str() {
                Some("IssueComment") => 0,
                Some("PullRequestReviewComment") => 1,
                Some("PullRequestReview") => 2,
                _ => return Err("invalidMessage"),
            }];
            append(&mut bytes, &target["id"])?;
            append(&mut bytes, &target["pullRequestID"])?;
            Ok(Request::Read(COMMENT, bytes, Expected::Comment))
        }
        "fileText" => {
            let mut bytes = Vec::new();
            append(&mut bytes, &fields["path"])?;
            append(&mut bytes, &fields["head"])?;
            Ok(Request::Read(FILE_TEXT, bytes, Expected::FileText))
        }
        "fileViewed" => {
            let mut bytes = Vec::new();
            append(&mut bytes, &fields["path"])?;
            bytes.extend(cursor(fields)?);
            for field in ["id", "baseRefOid", "headRefOid"] {
                append(&mut bytes, &fields["expected"][field])?;
            }
            Ok(Request::Read(FILE_VIEWED, bytes, Expected::FileViewed))
        }
        "patchPage" => {
            let page = &fields["_0"];
            let number = page["number"].as_u64().filter(|n| (1..=30).contains(n));
            let (Some(number), Some(offset)) = (number, fields["offset"].as_u64()) else {
                return Err("invalidMessage");
            };
            let key = PatchKey(page.clone());
            match usize::try_from(offset) {
                Ok(0) => {
                    let mut bytes = vec![number as u8];
                    for field in ["id", "baseRefOid", "headRefOid"] {
                        append(&mut bytes, &page["revision"][field])?;
                    }
                    if !page["commit"].is_null() {
                        append(&mut bytes, &page["commit"])?;
                    }
                    Ok(Request::Read(PATCH, bytes, Expected::Patch(key)))
                }
                Ok(offset) if offset < PAGE_LIMIT => Ok(Request::Chunk(key, offset)),
                _ => Err("invalidMessage"),
            }
        }
        "confirmComment" | "confirmLineComment" | "confirmFileComment" | "confirmReview" => {
            let (code, rest) = writes::confirmation(name, fields)?;
            let review = name == "confirmReview";
            Ok(Request::Read(code, rest, Expected::Confirm { review }))
        }
        _ => Err("unavailable"),
    }
}

/// The search text, then the cursor.
fn search(
    fields: &Value,
    code: u32,
    name: &'static str,
    connection: &'static str,
) -> Result<Request, &'static str> {
    let mut bytes = Vec::new();
    append(&mut bytes, &fields["query"])?;
    bytes.extend(cursor(fields)?);
    let expected = Expected::Search { name, connection };
    Ok(Request::Read(code, bytes, expected))
}

/// The cursor flag and text.
fn cursor(fields: &Value) -> Result<Vec<u8>, &'static str> {
    match &fields["after"] {
        Value::Null => Ok(vec![0]),
        after => {
            let mut bytes = vec![1];
            append(&mut bytes, after)?;
            Ok(bytes)
        }
    }
}

fn append(bytes: &mut Vec<u8>, text: &Value) -> Result<(), &'static str> {
    let text = text.as_str().ok_or("invalidMessage")?;
    if bytes.len() + 2 + text.len() > INPUT_LIMIT {
        return Err("capacityExceeded");
    }
    bytes.extend((text.len() as u16).to_be_bytes());
    bytes.extend(text.as_bytes());
    Ok(())
}

fn read_reply(name: &str, value: Value) -> Value {
    read_reply_value(name, json!({"_0": value}))
}

/// A read reply whose case may have no value.
fn read_reply_value(name: &str, case: Value) -> Value {
    json!({"read": {"_0": {"viewer": {"_0": {name: case}}}}})
}

/// The reply of one GraphQL read.
pub(crate) fn reply(
    expected: &Expected,
    bytes: &[u8],
    issuer: &shape::Issuer,
) -> Result<Value, &'static str> {
    // A checks reply starts with the reference that the bridge issued, if any.
    let (id, bytes) = match (expected, bytes) {
        (Expected::Checks, [0, rest @ ..]) => (None, rest),
        (Expected::Checks, [1, rest @ ..]) => {
            let (id, rest) = rest.split_first_chunk::<16>().ok_or("invalidMessage")?;
            (Some(Uuid::from_bytes(*id)), rest)
        }
        (Expected::Checks, _) => return Err("invalidMessage"),
        _ => (None, bytes),
    };
    // The one reply that is not JSON.
    if matches!(expected, Expected::FileViewed) {
        return match bytes {
            [viewed @ (0 | 1)] => Ok(read_reply("fileViewed", (*viewed == 1).into())),
            _ => Err("invalidMessage"),
        };
    }
    let mut envelope: Value = serde_json::from_slice(bytes).map_err(|_| "invalidMessage")?;
    // Indexing an odd shape mutably panics, so take each part with a pointer.
    let mut take = |path: &str| {
        envelope
            .pointer_mut(path)
            .map(Value::take)
            .unwrap_or_default()
    };
    // The text of the file stays as GitHub sent it. A path that the commit does not have
    // gives an empty reply.
    if matches!(expected, Expected::FileText) {
        let blob = take("/data/repository/object");
        let blob = if blob.is_object() { blob } else { json!({}) };
        return Ok(read_reply("fileText", blob));
    }
    let (name, mut value) = match expected {
        Expected::Replies => ("replies", take("/data/node/comments")),
        Expected::Comment => ("comment", take("/data/node")),
        Expected::Search { name, connection } => {
            let mut page = take(&format!("/data/repository/{connection}"));
            // A repository that a user owns has no owner teams or projects.
            if page.is_null() && connection.starts_with("owner/") {
                page = json!({"nodes": [],
                    "pageInfo": {"hasNextPage": false, "endCursor": null}});
            }
            (*name, page)
        }
        expected => {
            let mut pull_request = take("/data/repository/pullRequest");
            let mut part = |name: &str| {
                let part = pull_request.get_mut(name).map(Value::take);
                part.unwrap_or_default()
            };
            match expected {
                Expected::Files => ("files", pull_request),
                Expected::Summary => ("summary", pull_request),
                Expected::LifecycleStatus => ("lifecycleStatus", pull_request),
                Expected::Activity => ("activity", part("timelineItems")),
                Expected::Threads => ("threads", part("reviewThreads")),
                Expected::ProjectItems => ("projectItems", part("projectItems")),
                Expected::ReviewRequests => ("reviewRequests", pull_request),
                Expected::Checks => {
                    let mut page = shape::checks(&mut pull_request)?;
                    if let Some(id) = id {
                        let head = page.get("headRefOid").and_then(Value::as_str);
                        let reference = issuer.reference(id, head.ok_or("invalidMessage")?);
                        page.insert("actionsReference".into(), reference);
                    }
                    // The rows are already normal.
                    return Ok(read_reply("checks", page.into()));
                }
                Expected::Replies
                | Expected::Comment
                | Expected::FileViewed
                | Expected::FileText
                | Expected::Search { .. }
                | Expected::Patch(_)
                | Expected::Actions(_)
                | Expected::JobLog
                | Expected::Write { .. }
                | Expected::ViewerWrite { .. }
                | Expected::Confirm { .. } => {
                    return Err("invalidMessage");
                }
            }
        }
    };
    if !value.is_object() {
        return Err("invalidMessage");
    }
    if matches!(expected, Expected::Activity) {
        shape::activity(&mut value)?;
    }
    if matches!(expected, Expected::ReviewRequests) {
        shape::review_requests(&mut value)?;
    }
    shape::normalize(&mut value)?;
    Ok(read_reply(name, value))
}

/// The REST patches as the frontend reads them, in one byte sequence.
pub(crate) fn patches(bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    let files: Vec<Map<String, Value>> =
        serde_json::from_slice(bytes).map_err(|_| "invalidMessage")?;
    let mut patches = Vec::with_capacity(files.len());
    for mut file in files {
        let mut patch = Map::new();
        for (field, required) in [
            ("filename", true),
            ("previous_filename", false),
            ("sha", true),
            ("patch", false),
        ] {
            match file.remove(field) {
                Some(value @ Value::String(_)) => {
                    patch.insert(field.into(), value);
                }
                None | Some(Value::Null) if !required => {}
                _ => return Err("invalidMessage"),
            }
        }
        if !patch.contains_key("patch") {
            let reason = "GitHub did not supply a text patch for this file.";
            patch.insert("unavailable".into(), reason.into());
        }
        patches.push(Value::Object(patch));
    }
    let bytes = serde_json::to_vec(&patches).map_err(|_| "invalidMessage")?;
    if bytes.len() > PAGE_LIMIT {
        return Err("responseTooLarge");
    }
    Ok(bytes)
}

/// Patch pages that still have chunks to deliver, by scope and page.
#[derive(Default)]
pub(crate) struct Transfers(VecDeque<Transfer>);

struct Transfer {
    key: (u64, PatchKey),
    bytes: Vec<u8>,
    offset: usize,
}

impl Transfers {
    /// The first chunk of a new page. It replaces an unfinished transfer of the same page.
    pub(crate) fn start(&mut self, key: (u64, PatchKey), bytes: Vec<u8>) -> Value {
        self.0.retain(|transfer| transfer.key != key);
        self.chunk(Transfer {
            key,
            bytes,
            offset: 0,
        })
    }

    pub(crate) fn next(&mut self, key: (u64, PatchKey), offset: usize) -> Option<Value> {
        let index = self
            .0
            .iter()
            .position(|transfer| transfer.key == key && transfer.offset == offset)?;
        let transfer = self.0.remove(index)?;
        Some(self.chunk(transfer))
    }

    pub(crate) fn close(&mut self, scope: u64) {
        self.0.retain(|transfer| transfer.key.0 != scope);
    }

    fn chunk(&mut self, mut transfer: Transfer) -> Value {
        let end = (transfer.offset + CHUNK).min(transfer.bytes.len());
        let next = (end < transfer.bytes.len()).then_some(end);
        let mut chunk = json!({
            "page": transfer.key.1.0,
            "bytes": base64(&transfer.bytes[transfer.offset..end]),
        });
        if let Some(next) = next {
            chunk["nextOffset"] = next.into();
            transfer.offset = next;
            let retained =
                |held: &VecDeque<Transfer>| -> usize { held.iter().map(|t| t.bytes.len()).sum() };
            while !self.0.is_empty()
                && (self.0.len() >= TRANSFERS
                    || retained(&self.0) + transfer.bytes.len() > RETAINED_LIMIT)
            {
                self.0.pop_front();
            }
            self.0.push_back(transfer);
        }
        read_reply("patchPage", chunk)
    }
}

/// Swift writes `Data` as standard base64 with padding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let mut word = [0; 4];
        word[1..=group.len()].copy_from_slice(group);
        let word = u32::from_be_bytes(word);
        for index in 0..4 {
            text.push(match index <= group.len() {
                true => ALPHABET[(word >> (18 - 6 * index)) as usize & 63] as char,
                false => '=',
            });
        }
    }
    text
}
