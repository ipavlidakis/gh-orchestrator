//! The Actions details of one check of a pull request. It ports `RustBackendActionsCodec`.

use super::{Address, append};
use crate::dashboard::{date, issued};
use crate::settings::Input;
use serde_json::{Map, Value, json};
use uuid::Uuid;

// `GH_BRIDGE_ACTIONS_*`: the target codes, shifted for a viewer origin.
const VIEWER: u32 = 3;
const RUN: u32 = 0;
const JOB: u32 = 1;
const JOB_WITH_RUN: u32 = 2;
const INVALID: &str = "invalidMessage";

/// The bridge command and its input after the generation, and the address of the pull request,
/// for the `details` of one reference that a read of this scope issued. `address` is the pull
/// request of a viewer scope; `listed` says whether this scope's dashboard shows the reference.
pub(crate) fn request(
    address: Option<&Address>,
    listed: impl Fn(&Value) -> bool,
    read: &Value,
) -> Result<(u32, Vec<u8>, Value), &'static str> {
    let details = &read["details"];
    let dashboard = &details["_0"]["dashboard"]["_0"];
    let (origin, mut bytes, wire) = if dashboard.is_object() {
        if !listed(dashboard) {
            return Err("expiredReference");
        }
        (0, issued(dashboard)?, dashboard["address"].clone())
    } else {
        let address = address.ok_or("unavailable")?;
        let reference = &details["_0"]["viewer"]["_0"];
        (VIEWER, viewer(address, reference)?, address.wire())
    };
    let target = &details["target"];
    let id = |value: &Value| value.as_u64().ok_or(INVALID);
    let code = if target["run"].is_object() {
        bytes.extend(id(&target["run"]["id"])?.to_be_bytes());
        RUN
    } else {
        bytes.extend(id(&target["job"]["id"])?.to_be_bytes());
        match &target["job"]["runID"] {
            Value::Null => JOB,
            run => {
                bytes.extend(id(run)?.to_be_bytes());
                JOB_WITH_RUN
            }
        }
    };
    Ok((origin + code, bytes, wire))
}

fn viewer(address: &Address, reference: &Value) -> Result<Vec<u8>, &'static str> {
    // ponytail: retries join with their slice.
    if !reference.is_object() {
        return Err("unavailable");
    }
    let wire = address.wire();
    if reference["address"] != wire || reference["scope"] != json!({"pullRequest": {"_0": wire}}) {
        return Err("expiredReference");
    }
    let mut bytes = Vec::new();
    let generation = &reference["generation"];
    for id in [
        &reference["incarnation"],
        &generation["account"],
        &generation["configuration"],
    ] {
        bytes.extend(uuid(id)?.as_bytes());
    }
    bytes.extend(generation["epoch"].as_u64().ok_or(INVALID)?.to_be_bytes());
    bytes.extend(uuid(&reference["id"])?.as_bytes());
    bytes.extend(address.bytes()?);
    append(&mut bytes, &reference["head"])?;
    match &reference["base"] {
        Value::Null => bytes.push(0),
        base => {
            bytes.push(1);
            append(&mut bytes, base)?;
        }
    }
    Ok(bytes)
}

fn uuid(value: &Value) -> Result<Uuid, &'static str> {
    let text = value.as_str().ok_or(INVALID)?;
    Uuid::parse_str(text).map_err(|_| INVALID)
}

/// The log preview: how it was cut, then its text.
pub(crate) fn log_reply(bytes: &[u8]) -> Result<Value, &'static str> {
    let (cut, text) = bytes.split_first().ok_or(INVALID)?;
    let text = std::str::from_utf8(text).map_err(|_| INVALID)?;
    let mut log = json!({"text": text});
    match cut {
        0 => {}
        1 => log["truncation"] = "beginning".into(),
        2 => log["truncation"] = "end".into(),
        _ => return Err(INVALID),
    }
    Ok(json!({"read": {"_0": {"actionsFeature": {"_0": {"jobLog": {"_0": log}}}}}}))
}

/// The details reply. `selection` names it for the later log and retry commands.
pub(crate) fn reply(bytes: &[u8], selection: Uuid, address: &Value) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let mut details = Map::new();
    details.insert("viewerCanRetry".into(), flag(&mut input)?.into());
    details.insert("retryLimitReached".into(), flag(&mut input)?.into());
    details.insert("runID".into(), integer(&mut input)?.into());
    details.insert("runAttempt".into(), integer(&mut input)?.into());
    details.insert("runStatus".into(), input.text()?.into());
    text(&mut input, &mut details, "runConclusion")?;
    text(&mut input, &mut details, "runURL")?;
    let job = flag(&mut input)?;
    if job {
        details.insert("jobID".into(), integer(&mut input)?.into());
        if flag(&mut input)? {
            details.insert("jobAttempt".into(), integer(&mut input)?.into());
        }
        details.insert("jobStatus".into(), input.text()?.into());
        text(&mut input, &mut details, "jobConclusion")?;
        text(&mut input, &mut details, "jobURL")?;
    }
    if job && !input.0.is_empty() {
        let mut summary = Map::new();
        text(&mut input, &mut summary, "name")?;
        for name in ["startedAt", "completedAt"] {
            if flag(&mut input)? {
                let seconds = i64::from_be_bytes(input.take()?);
                let nanos = u32::from_be_bytes(input.take()?);
                let instant = seconds as f64 + f64::from(nanos) / 1e9;
                summary.insert(name.into(), date(instant));
            }
        }
        text(&mut input, &mut summary, "failedStep")?;
        details.insert("jobSummary".into(), summary.into());
    }
    if !input.0.is_empty() {
        return Err(INVALID);
    }
    let selection = json!({"id": selection, "address": address});
    Ok(json!({"read": {"_0": {"actionsFeature": {"_0": {
        "details": {"_0": selection, "_1": details}
    }}}}}))
}

fn flag(input: &mut Input) -> Result<bool, &'static str> {
    match input.take()? {
        [0] => Ok(false),
        [1] => Ok(true),
        _ => Err(INVALID),
    }
}

fn integer(input: &mut Input) -> Result<i64, &'static str> {
    Ok(i64::from_be_bytes(input.take()?))
}

/// An optional text. The host gives the bridge an empty link for one that it refuses.
fn text(
    input: &mut Input,
    fields: &mut Map<String, Value>,
    name: &str,
) -> Result<(), &'static str> {
    if flag(input)? {
        let text = input.text()?;
        if !text.is_empty() {
            fields.insert(name.into(), text.into());
        }
    }
    Ok(())
}
