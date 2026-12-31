//! The commits of a pull request and the files of one commit, from the REST API.
//!
//! "List commits on a pull request" gives at most 250 commits. "Get a commit" gives the files in
//! pages of 300 and at most 3,000 of them. Both are reduced here to what the viewer shows.
use super::{PATCH_BYTE_LIMIT, ViewerError, ViewerFilesError, field, optional, string};
use crate::json::{self, Value, append_json_string, swift_integer};
use crate::reads::PATCH_RESPONSE_BYTES;

/// Commits in one page of the commit list.
pub const COMMIT_PAGE_SIZE: usize = 100;
const COMMIT_PAGES: usize = 250usize.div_ceil(COMMIT_PAGE_SIZE);
/// Files in one page of a commit.
pub const COMMIT_FILE_PAGE_SIZE: usize = 300;
const COMMIT_FILE_PAGES: usize = 3_000 / COMMIT_FILE_PAGE_SIZE;

/// Which list of changes a page belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PatchSource {
    PullRequest,
    /// The commits of the pull request.
    Commits,
    /// The files of the commit with this object ID.
    Commit(String),
}

impl PatchSource {
    /// The wire form: nothing for the pull request, an empty text for its commits, else an
    /// object ID. The ID becomes part of a request path, so only a full hex ID is accepted.
    pub fn parse(text: Option<&str>) -> Option<Self> {
        match text {
            None => Some(Self::PullRequest),
            Some("") => Some(Self::Commits),
            Some(id) if is_object_id(id) => Some(Self::Commit(id.into())),
            Some(_) => None,
        }
    }

    pub(super) fn has_page(&self, number: usize) -> bool {
        let pages = match self {
            Self::PullRequest => super::PATCH_PAGE_LIMIT,
            Self::Commits => COMMIT_PAGES,
            Self::Commit(_) => COMMIT_FILE_PAGES,
        };
        (1..=pages).contains(&number)
    }
}

fn is_object_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The reply that the viewer gets for a commit list or a commit, as JSON.
pub(super) fn payload(source: &PatchSource, bytes: &[u8]) -> Result<Vec<u8>, ViewerFilesError> {
    let value = json::parse(bytes, PATCH_RESPONSE_BYTES).map_err(ViewerFilesError::Json)?;
    let mut out = String::from("[");
    match source {
        PatchSource::Commits => {
            let rows = rows(Some(&value), "commits", COMMIT_PAGE_SIZE)?;
            for row in rows {
                separate(&mut out);
                append_commit(&mut out, row)?;
            }
        }
        PatchSource::Commit(id) => {
            // Never publish another commit's files under this ID.
            if field(&value, "sha", Value::as_str)? != id {
                return Err(ViewerFilesError::InvalidField("sha"));
            }
            let rows = rows(value.get("files"), "files", COMMIT_FILE_PAGE_SIZE)?;
            for row in rows {
                separate(&mut out);
                append_file(&mut out, row)?;
            }
        }
        PatchSource::PullRequest => return Err(ViewerError::UnexpectedReply.into()),
    }
    out.push(']');
    if out.len() > PATCH_BYTE_LIMIT {
        return Err(ViewerError::PatchLimit.into());
    }
    Ok(out.into_bytes())
}

fn rows<'a>(
    value: Option<&'a Value>,
    name: &'static str,
    limit: usize,
) -> Result<&'a [Value], ViewerFilesError> {
    let rows = value
        .and_then(Value::as_array)
        .ok_or(ViewerFilesError::InvalidField(name))?;
    if rows.len() > limit {
        return Err(ViewerError::InvalidPatchPage.into());
    }
    Ok(rows)
}

fn separate(out: &mut String) {
    if out.len() > 1 {
        out.push(',');
    }
}

fn append_commit(out: &mut String, row: &Value) -> Result<(), ViewerFilesError> {
    let id = field(row, "sha", string)?;
    if !is_object_id(&id) {
        return Err(ViewerFilesError::InvalidField("sha"));
    }
    let message = row
        .get("commit")
        .ok_or(ViewerFilesError::InvalidField("commit"))?;
    let message = field(message, "message", string)?;
    let parents = field(row, "parents", Value::as_array)?.len();
    out.push_str("{\"sha\":");
    append_json_string(out, &id);
    // Only the first line is shown.
    out.push_str(",\"message\":");
    append_json_string(out, message.lines().next().unwrap_or_default());
    out.push_str(&format!(",\"parents\":{parents}}}"));
    Ok(())
}

fn append_file(out: &mut String, row: &Value) -> Result<(), ViewerFilesError> {
    out.push_str("{\"filename\":");
    append_json_string(out, &field(row, "filename", string)?);
    for name in ["status", "sha"] {
        out.push_str(&format!(",\"{name}\":"));
        append_json_string(out, &optional(row, name, string)?.unwrap_or_default());
    }
    for name in ["additions", "deletions"] {
        out.push_str(&format!(",\"{name}\":{}", field(row, name, swift_integer)?));
    }
    if let Some(previous) = optional(row, "previous_filename", string)? {
        out.push_str(",\"previous_filename\":");
        append_json_string(out, &previous);
    }
    match optional(row, "patch", string)? {
        Some(patch) => {
            out.push_str(",\"patch\":");
            append_json_string(out, &patch);
        }
        None => {
            out.push_str(",\"unavailable\":\"GitHub did not supply a text patch for this file.\"")
        }
    }
    out.push('}');
    Ok(())
}
