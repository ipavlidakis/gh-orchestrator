//! The viewer writes: the bridge input, and the replies. They port
//! `RustBackendViewerWriteCodec`. No text of the user goes into an error.

mod decode;

use decode::{activity, comment};
use serde_json::{Value, json};
use uuid::Uuid;

// `GH_BRIDGE_VIEWER_*`.
const FILE_VIEWED: u32 = 0;
const EDIT: u32 = 1;
const LIFECYCLE: u32 = 2;
const MERGE: u32 = 3;
const TEXT: u32 = 4;
const TASK: u32 = 5;
const RESOLVE: u32 = 8;
const REACT: u32 = 9;
const DELETE: u32 = 7;
const ADD_COMMENT: u32 = 10;
const REPLY: u32 = 11;
const LINE_COMMENT: u32 = 12;
const REVIEW: u32 = 13;
const CONFIRM_COMMENT: u32 = 14;
const CONFIRM_LINE: u32 = 15;
const CONFIRM_REVIEW: u32 = 16;
const FILE_COMMENT: u32 = 17;
const CONFIRM_FILE_COMMENT: u32 = 18;
/// `PRReviewEvent`, in the bridge's order.
const EVENTS: [&str; 3] = ["COMMENT", "APPROVE", "REQUEST_CHANGES"];
/// `FileViewedReason` and `FileViewedCode`, in the bridge's order.
const VIEWED_REASONS: [&str; 6] = [
    "accessDenied",
    "targetUnavailable",
    "rejected",
    "oauthAppRestricted",
    "samlRequired",
    "ipNotAllowed",
];
const VIEWED_CODES: [&str; 5] = [
    "forbidden",
    "unauthorized",
    "insufficientScopes",
    "notFound",
    "unprocessable",
];
/// `PRReviewRejection`, in the bridge's order.
const REJECTIONS: [&str; 6] = [
    "invalidContent",
    "staleRevision",
    "closed",
    "archived",
    "locked",
    "ownPullRequest",
];

/// `GH_BRIDGE_MAX_BODY`.
const INPUT_LIMIT: usize = 256 * 1024;
/// Seconds from 1970 to Foundation's reference date.
const REFERENCE: f64 = 978_307_200.;
const INVALID: &str = "invalidMessage";
/// `PRLifecycleAction`, `PRLifecycleStatus.State`, `PRMergeAction` and `PRMergeMethod`,
/// each in the bridge's order.
const LIFECYCLE_ACTIONS: [&str; 8] = [
    "readyForReview",
    "convertToDraft",
    "close",
    "reopen",
    "archive",
    "unarchive",
    "lock",
    "unlock",
];
const STATES: [&str; 3] = ["OPEN", "CLOSED", "MERGED"];
const MERGE_ACTIONS: [&str; 3] = ["merge", "enableAutoMerge", "disableAutoMerge"];
const METHODS: [&str; 3] = ["MERGE", "SQUASH", "REBASE"];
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

/// What the success of a write carries.
#[derive(Clone, Copy)]
pub(crate) enum Reply {
    Acknowledged,
    Comment,
    Review,
    Text,
    Description,
    Resolution,
    Reaction,
    Lifecycle,
    Merge,
}

/// The bridge command of one write, the end of its input, and its reply.
pub(crate) fn operation(operation: &Value) -> Result<(u32, Vec<u8>, Reply), &'static str> {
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
        "addLineComment" => {
            input.selection(&fields["selection"])?;
            input.text(&fields["body"])?;
            input.revision(&fields["expected"])?;
            LINE_COMMENT
        }
        "addFileComment" => {
            input.text(&fields["path"])?;
            input.text(&fields["body"])?;
            input.revision(&fields["expected"])?;
            FILE_COMMENT
        }
        "submitReview" => {
            let review = &fields["_0"];
            input.0.extend(Uuid::new_v4().as_bytes());
            input.revision(&review["revision"])?;
            input.position(&EVENTS, &review["event"])?;
            input.text(&review["body"])?;
            let annotations = review["annotations"].as_array().ok_or(INVALID)?;
            input.count(annotations.len())?;
            for annotation in annotations {
                input.selection(&annotation["selection"])?;
                input.text(&annotation["body"])?;
            }
            REVIEW
        }
        "setFileViewed" => {
            input.text(&fields["path"])?;
            input.flag(&fields["viewed"])?;
            input.revision(&fields["expected"])?;
            FILE_VIEWED
        }
        "updateText" => {
            for name in ["title", "body", "expectedTitle", "expectedBody"] {
                input.text(&fields[name])?;
            }
            TEXT
        }
        "setDescriptionTask" => {
            let offset = fields["offset"].as_i64().ok_or(INVALID)?;
            input.0.extend(offset.to_be_bytes());
            input.flag(&fields["checked"])?;
            input.text(&fields["expectedBody"])?;
            TASK
        }
        "setResolved" => {
            input.text(&fields["threadID"])?;
            input.flag(&fields["resolved"])?;
            RESOLVE
        }
        "setReaction" => {
            input.text(&fields["subjectID"])?;
            input.position(&REACTIONS, &fields["content"])?;
            input.flag(&fields["added"])?;
            REACT
        }
        "updateLifecycle" => {
            input.position(&LIFECYCLE_ACTIONS, &fields["action"])?;
            let expected = &fields["expected"];
            input.text(&expected["id"])?;
            input.position(&STATES, &expected["state"])?;
            input.flag(&expected["isDraft"])?;
            LIFECYCLE
        }
        // Every field is what the user saw and chose. None has a default.
        "merge" => {
            let merge = &fields["_0"];
            let action = merge["action"].as_object().filter(|cases| cases.len() == 1);
            let action = action
                .and_then(|cases| cases.keys().next())
                .ok_or(INVALID)?;
            input.position(&MERGE_ACTIONS, &Value::from(action.as_str()))?;
            input.position(&METHODS, &merge["method"])?;
            input.text(&merge["expectedHeadOID"])?;
            input.text(&merge["expectedBaseRefName"])?;
            input.flag(&merge["bypassRules"])?;
            MERGE
        }
        // ponytail: the other writes join with their slices.
        _ => return Err("unavailable"),
    };
    let reply = match code {
        DELETE | FILE_VIEWED => Reply::Acknowledged,
        TEXT => Reply::Text,
        TASK => Reply::Description,
        RESOLVE => Reply::Resolution,
        REACT => Reply::Reaction,
        LIFECYCLE => Reply::Lifecycle,
        MERGE => Reply::Merge,
        REVIEW => Reply::Review,
        _ => Reply::Comment,
    };
    Ok((code, input.bounded()?, reply))
}

/// The read that looks for what a write that ended as uncertain created.
pub(crate) fn confirmation(name: &str, fields: &Value) -> Result<(u32, Vec<u8>), &'static str> {
    let mut input = Output(Uuid::new_v4().as_bytes().to_vec());
    let code = match name {
        "confirmReview" => {
            let attempt = fields["attempt"].as_str();
            let attempt = attempt.and_then(|id| Uuid::parse_str(id).ok());
            input.0.extend(attempt.ok_or(INVALID)?.as_bytes());
            return Ok((CONFIRM_REVIEW, input.bounded()?));
        }
        "confirmComment" => {
            let thread = &fields["threadID"];
            input.0.push(u8::from(!thread.is_null()));
            if !thread.is_null() {
                input.text(thread)?;
            }
            CONFIRM_COMMENT
        }
        "confirmLineComment" => {
            input.selection(&fields["selection"])?;
            CONFIRM_LINE
        }
        "confirmFileComment" => {
            input.text(&fields["path"])?;
            CONFIRM_FILE_COMMENT
        }
        _ => return Err(INVALID),
    };
    let confirmation = &fields["confirmation"];
    input.text(&confirmation["body"])?;
    input.date(&confirmation["started"])?;
    let known = confirmation["knownIDs"].as_array().ok_or(INVALID)?;
    input.count(known.len())?;
    for id in known {
        input.text(id)?;
    }
    Ok((code, input.bounded()?))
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

    /// The place of a name in the bridge's order, as one byte.
    fn position(&mut self, names: &[&str], value: &Value) -> Result<(), &'static str> {
        let index = names.iter().position(|name| value == name);
        self.0.push(index.ok_or(INVALID)? as u8);
        Ok(())
    }

    fn flag(&mut self, value: &Value) -> Result<(), &'static str> {
        self.0.push(u8::from(value.as_bool().ok_or(INVALID)?));
        Ok(())
    }

    fn count(&mut self, count: usize) -> Result<(), &'static str> {
        let count = u32::try_from(count).map_err(|_| "capacityExceeded")?;
        self.0.extend(count.to_be_bytes());
        Ok(())
    }

    fn selection(&mut self, selection: &Value) -> Result<(), &'static str> {
        self.text(&selection["path"])?;
        for name in ["start", "end"] {
            self.0
                .extend(selection[name].as_i64().ok_or(INVALID)?.to_be_bytes());
        }
        for name in ["startSide", "endSide"] {
            self.0.push(match selection[name].as_str() {
                Some("LEFT") => 0,
                Some("RIGHT") => 1,
                _ => return Err(INVALID),
            });
        }
        Ok(())
    }

    fn revision(&mut self, revision: &Value) -> Result<(), &'static str> {
        for name in ["id", "baseRefOid", "headRefOid"] {
            self.text(&revision[name])?;
        }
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
pub(crate) fn written(reply: Reply, bytes: &[u8]) -> Result<Value, &'static str> {
    let (name, value) = match reply {
        Reply::Acknowledged if bytes.is_empty() => ("acknowledged", None),
        Reply::Acknowledged => return Err(INVALID),
        Reply::Comment => ("comment", Some(comment(bytes)?)),
        Reply::Review => ("review", Some(activity(bytes)?)),
        Reply::Text => {
            let names = ["id", "title", "body", "bodyHTML"];
            ("text", Some(decode::text(&names, bytes)?))
        }
        Reply::Description => {
            let names = ["id", "body", "bodyHTML"];
            ("description", Some(decode::text(&names, bytes)?))
        }
        Reply::Resolution => ("resolution", Some(decode::resolution(bytes)?)),
        Reply::Reaction => ("reaction", Some(decode::reaction(bytes)?)),
        Reply::Lifecycle => ("lifecycle", Some(decode::lifecycle(bytes)?)),
        Reply::Merge => ("merge", Some(decode::merge(bytes)?)),
    };
    let reply = match value {
        Some(value) => json!({name: {"_0": value}}),
        None => json!({name: {}}),
    };
    Ok(json!({"written": {"_0": {"viewer": {"_0": reply}}}}))
}

/// What a confirmation found. No bytes are no match.
pub(crate) fn confirmed(review: bool, bytes: &[u8]) -> Result<Value, &'static str> {
    let (name, decode): (_, fn(&[u8]) -> _) = match review {
        true => ("confirmedReview", activity),
        false => ("confirmedComment", comment),
    };
    let found = match bytes.is_empty() {
        true => json!({}),
        false => json!({"_0": decode(bytes)?}),
    };
    Ok(super::read_reply_value(name, found))
}

/// The codes that only a write ends with. `None` leaves the code to the reads.
pub(crate) fn failure(code: u32, value: u64, payload: &[u8], command: Uuid) -> Option<Value> {
    let backend = |reason: Value| json!({"backend": {"_0": reason}});
    let viewer =
        |name: &str, reason: &str| backend(json!({"viewer": {"_0": {name: {"_0": {reason: {}}}}}}));
    let rejected = |reason: &str| viewer("actionRejected", reason);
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
        47 => rejected("staleLifecycle"),
        48 => rejected("unavailableLifecycle"),
        53 => rejected("refusedMerge"),
        49 => {
            let reason = usize::try_from(value).ok()?;
            viewer("reviewRejected", REJECTIONS.get(reason)?)
        }
        // Zero is the generic rejection, which the reads know.
        15 if value != 0 => viewed(value, payload),
        _ => return None,
    })
}

/// The reason that a Viewed change keeps, as `viewed_graph_ql_value` packs it: the reason,
/// the code, then 1 for a sent mutation. The payload is GitHub's request ID.
fn viewed(value: u64, payload: &[u8]) -> Value {
    let named = |names: &[&'static str], byte: u64| {
        let index = usize::try_from(byte & 0xFF).ok()?.checked_sub(1)?;
        names.get(index).copied()
    };
    let stage = match value >> 16 {
        0 => "preflight",
        _ => "mutation",
    };
    let reason = named(&VIEWED_REASONS, value).unwrap_or(VIEWED_REASONS[0]);
    let mut failure = json!({"stage": stage, "reason": reason});
    if let Some(code) = named(&VIEWED_CODES, value >> 8) {
        failure["code"] = code.into();
    }
    let request = std::str::from_utf8(payload).ok();
    if let Some(request) = request.filter(|request| !request.is_empty()) {
        failure["requestID"] = request.into();
    }
    json!({"backend": {"_0": {"viewer": {"_0": {"fileViewedGraphQL": failure}}}}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_keeps_the_order_of_the_bridge_input() {
        let selection = json!({"path": "p", "start": 3, "end": 2,
            "startSide": "LEFT", "endSide": "RIGHT"});
        let review = json!({"revision": {"id": "i", "baseRefOid": "b", "headRefOid": "h"},
            "event": "REQUEST_CHANGES", "body": "s",
            "annotations": [{"selection": selection, "body": "a"}]});
        let (code, bytes, _) = operation(&json!({"submitReview": {"_0": review}})).unwrap();
        let text = |text: &str| [&[0, 0, 0, 1], text.as_bytes()].concat();
        let expected = [
            text("i"),
            text("b"),
            text("h"),
            vec![2],
            text("s"),
            vec![0, 0, 0, 1],
            text("p"),
            3i64.to_be_bytes().to_vec(),
            2i64.to_be_bytes().to_vec(),
            vec![0, 1],
            text("a"),
        ]
        .concat();
        // The mutation ID of 16 bytes comes first.
        assert_eq!((code, &bytes[16..]), (REVIEW, &expected[..]));
    }
}
