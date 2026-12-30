//! The viewer writes: the bridge input, and the replies. They port
//! `RustBackendViewerWriteCodec`. No text of the user goes into an error.

use crate::dashboard::date;
use serde_json::{Map, Value, json};
use uuid::Uuid;

// `GH_BRIDGE_VIEWER_*`.
const EDIT: u32 = 1;
const DELETE: u32 = 7;
const ADD_COMMENT: u32 = 10;
const REPLY: u32 = 11;
const CONFIRM_COMMENT: u32 = 14;

/// `GH_BRIDGE_MAX_BODY`.
const INPUT_LIMIT: usize = 256 * 1024;
/// Seconds from 1970 to Foundation's reference date.
const REFERENCE: f64 = 978_307_200.;
const INVALID: &str = "invalidMessage";
/// `PRReactionContent`, in its declared order.
const REACTIONS: [&str; 8] = [
    "THUMBS_UP",
    "THUMBS_DOWN",
    "LAUGH",
    "HOORAY",
    "CONFUSED",
    "HEART",
    "ROCKET",
    "EYES",
];

/// The bridge command of one write, the end of its input, and whether it answers with no value.
pub(crate) fn operation(operation: &Value) -> Result<(u32, Vec<u8>, bool), &'static str> {
    let case = operation.as_object().filter(|cases| cases.len() == 1);
    let (name, fields) = case.and_then(|cases| cases.iter().next()).ok_or(INVALID)?;
    let mut input = Output::default();
    let code = match name.as_str() {
        "addComment" => {
            input.text(&fields["pullRequestID"])?;
            input.text(&fields["body"])?;
            ADD_COMMENT
        }
        "reply" => {
            input.text(&fields["threadID"])?;
            input.text(&fields["body"])?;
            REPLY
        }
        "updateComment" => {
            let (target, expected) = (&fields["_0"], &fields["expected"]);
            input.0.push(match target["kind"].as_str() {
                Some("IssueComment") => 0,
                Some("PullRequestReviewComment") => 1,
                _ => return Err(INVALID),
            });
            input.text(&target["id"])?;
            input.text(&target["pullRequestID"])?;
            input.text(&fields["body"])?;
            input.text(&expected["body"])?;
            let edited = &expected["lastEditedAt"];
            input.0.push(u8::from(!edited.is_null()));
            if !edited.is_null() {
                input.date(edited)?;
            }
            EDIT
        }
        "deleteComment" => {
            input.text(&fields["commentID"])?;
            input.0.extend(Uuid::new_v4().as_bytes());
            DELETE
        }
        // ponytail: the other writes join with their slices.
        _ => return Err("unavailable"),
    };
    Ok((code, input.bounded()?, code == DELETE))
}

/// The read that looks for a comment whose write ended as uncertain.
pub(crate) fn confirmation(fields: &Value) -> Result<(u32, Vec<u8>), &'static str> {
    let mut input = Output(Uuid::new_v4().as_bytes().to_vec());
    let thread = &fields["threadID"];
    input.0.push(u8::from(!thread.is_null()));
    if !thread.is_null() {
        input.text(thread)?;
    }
    let confirmation = &fields["confirmation"];
    input.text(&confirmation["body"])?;
    input.date(&confirmation["started"])?;
    let known = confirmation["knownIDs"].as_array().ok_or(INVALID)?;
    let count = u32::try_from(known.len()).map_err(|_| "capacityExceeded")?;
    input.0.extend(count.to_be_bytes());
    for id in known {
        input.text(id)?;
    }
    Ok((CONFIRM_COMMENT, input.bounded()?))
}

#[derive(Default)]
struct Output(Vec<u8>);

impl Output {
    fn text(&mut self, value: &Value) -> Result<(), &'static str> {
        let text = value.as_str().ok_or(INVALID)?;
        let length = u32::try_from(text.len()).map_err(|_| "capacityExceeded")?;
        self.0.extend(length.to_be_bytes());
        self.0.extend(text.as_bytes());
        Ok(())
    }

    /// A Foundation date, as Unix seconds and nanoseconds.
    fn date(&mut self, value: &Value) -> Result<(), &'static str> {
        let time = value.as_f64().ok_or(INVALID)? + REFERENCE;
        let mut seconds = time.floor();
        let mut nanos = ((time - seconds) * 1e9).round();
        if nanos >= 1e9 {
            (seconds, nanos) = (seconds + 1., 0.);
        }
        if !(i64::MIN as f64..i64::MAX as f64).contains(&seconds) {
            return Err(INVALID);
        }
        self.0.extend((seconds as i64).to_be_bytes());
        self.0.extend((nanos as u32).to_be_bytes());
        Ok(())
    }

    fn bounded(self) -> Result<Vec<u8>, &'static str> {
        (self.0.len() <= INPUT_LIMIT)
            .then_some(self.0)
            .ok_or("capacityExceeded")
    }
}

/// The success of one write.
pub(crate) fn written(acknowledged: bool, bytes: &[u8]) -> Result<Value, &'static str> {
    let reply = match acknowledged {
        true if bytes.is_empty() => json!({"acknowledged": {}}),
        true => return Err(INVALID),
        false => json!({"comment": {"_0": comment(bytes)?}}),
    };
    Ok(json!({"written": {"_0": {"viewer": {"_0": reply}}}}))
}

/// The comment that a confirmation found. No bytes are no match.
pub(crate) fn confirmed(bytes: &[u8]) -> Result<Value, &'static str> {
    let found = match bytes.is_empty() {
        true => json!({}),
        false => json!({"_0": comment(bytes)?}),
    };
    Ok(super::read_reply_value("confirmedComment", found))
}

/// The codes that only a write ends with. `None` leaves the code to the reads.
pub(crate) fn failure(code: u32, command: Uuid) -> Option<Value> {
    let backend = |reason: Value| json!({"backend": {"_0": reason}});
    let rejected =
        |reason: &str| backend(json!({"viewer": {"_0": {"actionRejected": {"_0": {reason: {}}}}}}));
    Some(match code {
        // The bridge reads a 401 as signed out. For a sent write it is what GitHub answered,
        // and the session ends besides.
        3 => backend(json!({"viewer": {"_0": {"gitHub": {"_0": {"httpStatus": {"_0": 401}}}}}})),
        41 => backend(json!({"uncertain": {"command": command}})),
        42 => backend(json!({"alreadySubmitted": {}})),
        43 => backend(json!({"capacityExceeded": {}})),
        44 => rejected("unavailableComment"),
        45 => rejected("staleComment"),
        46 => rejected("emptyComment"),
        _ => return None,
    })
}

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
fn comment(bytes: &[u8]) -> Result<Value, &'static str> {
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
    for name in ["viewerDidAuthor", "viewerCanDelete", "viewerCanUpdate"] {
        input.optional_flag(&mut row, name)?;
    }
    input.optional(&mut row, "lastEditedAt", Input::date)?;
    input.optional_flag(&mut row, "viewerCanReact")?;
    input.optional(&mut row, "reactionGroups", Input::reactions)?;
    match input.0.is_empty() {
        true => Ok(row.into()),
        false => Err(INVALID),
    }
}
