//! The settings read codec, a port of `RustBackendSettingsCodec`. The Rust UI asks for four reads.

use serde_json::{Map, Value, json};

const VERSION: u8 = 1;
/// `GH_BRIDGE_MAX_SETTINGS_INPUT`.
const MAX_INPUT: usize = 4096;
const INVALID: &str = "invalidMessage";

/// The request bytes, the feature that a failure names and the case of the reply.
pub(crate) fn request(read: &Value) -> Result<(Vec<u8>, &'static str), &'static str> {
    let cases = read.as_object().filter(|cases| cases.len() == 1);
    let (name, payload) = cases.and_then(|c| c.iter().next()).ok_or(INVALID)?;
    let (kind, feature) = match name.as_str() {
        "repositories" => (0, "repositories"),
        "workflows" => (1, "workflows"),
        "jobNames" => (2, "jobNames"),
        "repository" => (6, "repository"),
        // ponytail: the Rust UI shows no insights, so there is no day start or time zone here.
        "insights" => return Err("unavailable"),
        _ => return Err(INVALID),
    };
    let mut bytes = vec![VERSION, kind];
    if kind != 0 {
        let owner = payload["_0"]["owner"].as_str().ok_or(INVALID)?;
        let repository = payload["_0"]["name"].as_str().ok_or(INVALID)?;
        let full = format!("{owner}/{repository}");
        let length = u16::try_from(full.len()).map_err(|_| "capacityExceeded")?;
        bytes.extend(length.to_be_bytes());
        bytes.extend(full.as_bytes());
    }
    if kind == 2 {
        let workflow = payload["workflow"]["id"].as_i64().ok_or(INVALID)?;
        bytes.extend(workflow.to_be_bytes());
    }
    if bytes.len() > MAX_INPUT {
        return Err("capacityExceeded");
    }
    Ok((bytes, feature))
}

/// The success reply for the bridge's bytes.
pub(crate) fn reply(feature: &str, bytes: &[u8]) -> Result<Value, &'static str> {
    let mut input = Input(bytes);
    let [version, kind] = input.take()?;
    let count = u32::from_be_bytes(input.take()?);
    let expected = match feature {
        "repositories" => 0,
        "workflows" => 1,
        "jobNames" => 2,
        _ => 4,
    };
    if version != VERSION || kind != expected || (kind == 4 && count != 1) {
        return Err(INVALID);
    }
    // A count beyond the bytes fails at its first missing row.
    let rows = (0..count)
        .map(|_| match kind {
            1 => input.workflow(),
            2 => input.text().map(Value::from),
            _ => input.repository(),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if !input.0.is_empty() {
        return Err(INVALID);
    }
    let value = match kind {
        4 => rows.into_iter().next().ok_or(INVALID)?,
        _ => rows.into(),
    };
    Ok(json!({"read": {"_0": {"settings": {"_0": {feature: {"_0": value}}}}}}))
}

pub(crate) struct Input<'a>(pub(crate) &'a [u8]);

impl<'a> Input<'a> {
    fn bytes(&mut self, count: usize) -> Result<&'a [u8], &'static str> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(INVALID)?;
        self.0 = rest;
        Ok(taken)
    }

    pub(crate) fn take<const N: usize>(&mut self) -> Result<[u8; N], &'static str> {
        self.bytes(N)?.try_into().map_err(|_| INVALID)
    }

    pub(crate) fn text(&mut self) -> Result<&'a str, &'static str> {
        let count = u16::from_be_bytes(self.take()?);
        std::str::from_utf8(self.bytes(count.into())?).map_err(|_| INVALID)
    }

    fn repository(&mut self) -> Result<Value, &'static str> {
        let (owner, name) = self.text()?.split_once('/').ok_or(INVALID)?;
        Ok(json!({"owner": owner, "name": name}))
    }

    fn workflow(&mut self) -> Result<Value, &'static str> {
        let mut row = Map::new();
        row.insert("id".into(), i64::from_be_bytes(self.take()?).into());
        for name in ["name", "path", "state"] {
            row.insert(name.into(), self.text()?.into());
        }
        for name in ["htmlURL", "badgeURL"] {
            match self.take()? {
                [0] => {}
                // The host gives the bridge an empty link for one that it refuses.
                [1] => match self.text()? {
                    "" => {}
                    url => {
                        row.insert(name.into(), url.into());
                    }
                },
                _ => return Err(INVALID),
            }
        }
        Ok(row.into())
    }
}
