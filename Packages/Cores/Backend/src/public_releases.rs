//! Codec for the independent, anonymous release transport.

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub name: Option<String>,
    pub notes: Option<String>,
    pub url: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<Asset>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Validator {
    Etag(String),
    LastModified(String),
}

#[derive(Default)]
pub struct Headers {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub cache_control: Option<String>,
    pub vary: Option<String>,
    pub remaining: Option<u64>,
    pub reset_at: Option<u64>,
    pub retry_after: Option<u64>,
}

pub struct Response {
    pub status: u16,
    pub headers: Headers,
    pub release: Option<Release>,
    pub message: String,
}

pub const METADATA_LIMIT: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    status: u16,
    etag: Option<String>,
    last_modified: Option<String>,
    cache_control: Option<String>,
    vary: Option<String>,
    remaining: Option<u64>,
    reset_at: Option<u64>,
    retry_after: Option<u64>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

impl From<GitHubRelease> for Release {
    fn from(value: GitHubRelease) -> Self {
        Self {
            tag: value.tag_name,
            name: value.name,
            notes: value.body,
            url: value.html_url,
            draft: value.draft,
            prerelease: value.prerelease,
            assets: value
                .assets
                .into_iter()
                .map(|asset| Asset {
                    name: asset.name,
                    url: asset.browser_download_url,
                    size: asset.size,
                })
                .collect(),
        }
    }
}

/// Where an app without the macOS updater reads the latest release.
pub trait ReleaseSource: Send + Sync {
    /// Blocks until GitHub answers. The request is anonymous.
    fn latest(&self, validator: Option<Validator>) -> Result<Response, String>;
}

pub fn response(bytes: &[u8]) -> Result<Response, String> {
    let error = || "The update transport returned invalid response metadata.".to_owned();
    let split = bytes
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or_else(error)?;
    let (metadata, body) = (&bytes[..split], &bytes[split + 1..]);
    if body.len() > METADATA_LIMIT {
        return Err(error());
    }
    let metadata: Metadata = serde_json::from_slice(metadata).map_err(|_| error())?;
    let release = if metadata.status == 200 {
        serde_json::from_slice::<GitHubRelease>(body)
            .ok()
            .map(Release::from)
    } else {
        None
    };
    let message = if matches!(metadata.status, 200 | 304) {
        String::new()
    } else {
        serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|value| {
                value["message"]
                    .as_str()
                    .map(|text| text.chars().take(256).collect())
            })
            .unwrap_or_default()
    };
    Ok(Response {
        status: metadata.status,
        headers: Headers {
            etag: metadata.etag,
            last_modified: metadata.last_modified,
            cache_control: metadata.cache_control,
            vary: metadata.vary,
            remaining: metadata.remaining,
            reset_at: metadata.reset_at,
            retry_after: metadata.retry_after,
        },
        release,
        message,
    })
}

pub fn check_payload(validator: Option<Validator>) -> Vec<u8> {
    let header = match validator {
        Some(Validator::Etag(value)) => json!({ "etag": value }),
        Some(Validator::LastModified(value)) => json!({ "lastModified": value }),
        None => json!({}),
    };
    header.to_string().into_bytes()
}

pub fn download_payload(version: &str, dmg: &Asset, checksum: &Asset) -> Vec<u8> {
    json!({
        "version": version,
        "dmg": { "url": dmg.url, "size": dmg.size },
        "checksum": { "url": checksum.url, "size": checksum.size },
    })
    .to_string()
    .into_bytes()
}
