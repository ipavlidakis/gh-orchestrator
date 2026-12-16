use gh_rust_frontend::updater::{
    Asset, Effect, Headers, METADATA_LIMIT, Release, Response, Validator,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub(super) fn request(effect: Effect) -> (i32, u64, Vec<u8>) {
    match effect {
        Effect::Check { id, validator } => {
            let header = match validator {
                Some(Validator::Etag(value)) => json!({ "etag": value }),
                Some(Validator::LastModified(value)) => json!({ "lastModified": value }),
                None => json!({}),
            };
            (1, id, header.to_string().into_bytes())
        }
        Effect::Download { id, offer } => {
            let payload = json!({
                "version": offer.version,
                "dmg": { "url": offer.dmg.url, "size": offer.dmg.size },
                "checksum": { "url": offer.checksum.url, "size": offer.checksum.size },
            });
            (2, id, payload.to_string().into_bytes())
        }
        Effect::Install { id } => (3, id, Vec::new()),
        Effect::Discard { id } => (4, id, Vec::new()),
    }
}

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

pub(super) fn response(bytes: &[u8]) -> Result<Response, String> {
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
