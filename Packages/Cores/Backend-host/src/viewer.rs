//! The viewer wire codecs: the frontend command, the bridge input and the replies. They port
//! `RustBackendViewerFilesCodec` and `BackendXPCViewerPatchTransfers`.

use serde_json::{Map, Value, json};
use std::collections::VecDeque;

// `GH_BRIDGE_VIEWER_*`.
pub(crate) const CATALOG: u32 = 1;
pub(crate) const PATCH: u32 = 2;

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

impl Address {
    fn wire(&self) -> Value {
        json!({"owner": self.owner, "repository": self.repository, "number": self.number})
    }

    /// The end of the `BIND_ADDRESS` input.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for text in [&self.owner, &self.repository] {
            bytes.extend((text.len() as u16).to_be_bytes());
            bytes.extend(text.as_bytes());
        }
        bytes.extend(self.number.to_be_bytes());
        bytes
    }
}

/// The patch page of one transfer, as the frontend names it.
#[derive(PartialEq)]
pub(crate) struct PatchKey(Value);

pub(crate) enum Request {
    /// The cursor flag and text.
    Files(Vec<u8>),
    /// The page number and revision.
    Patch(PatchKey, Vec<u8>),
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
        "files" => {
            let mut bytes = Vec::new();
            match &fields["after"] {
                Value::Null => bytes.push(0),
                after => {
                    bytes.push(1);
                    append(&mut bytes, after)?;
                }
            }
            Ok(Request::Files(bytes))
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
                    Ok(Request::Patch(key, bytes))
                }
                Ok(offset) if offset < PAGE_LIMIT => Ok(Request::Chunk(key, offset)),
                _ => Err("invalidMessage"),
            }
        }
        // ponytail: the conversation, check and Actions reads join with their codecs.
        _ => Err("unavailable"),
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
    json!({"read": {"_0": {"viewer": {"_0": {name: {"_0": value}}}}}})
}

/// The changed files page. GitHub's own field names are the reply's.
pub(crate) fn files(bytes: &[u8]) -> Result<Value, &'static str> {
    let mut envelope: Value = serde_json::from_slice(bytes).map_err(|_| "invalidMessage")?;
    let mut page = envelope["data"]["repository"]["pullRequest"].take();
    let nodes = page["files"]["nodes"]
        .as_array_mut()
        .ok_or("invalidMessage")?;
    // GitHub withholds a node as null or as an empty object.
    nodes.retain(|node| !node.is_null() && node.as_object().is_none_or(|node| !node.is_empty()));
    Ok(read_reply("files", page))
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
