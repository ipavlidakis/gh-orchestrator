pub use gh_backend::public_releases::{
    Asset, Headers, METADATA_LIMIT, Release, Response, Validator,
};
use std::cmp::Ordering;

const REPOSITORY: &str = "https://github.com/ipavlidakis/gh-orchestrator/releases/";
const DMG_LIMIT: u64 = 512 * 1024 * 1024;
const CHECKSUM_LIMIT: u64 = 16 * 1024;
const CACHE_LIFETIME: u64 = 600;
const SHORT_RETRY: u64 = 2;
const DEFAULT_THROTTLE: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub name: String,
    pub notes: Option<String>,
    pub url: String,
    pub dmg: Asset,
    pub checksum: Asset,
}

fn storable(headers: &Headers) -> bool {
    !headers.cache_control.as_ref().is_some_and(|value| {
        value
            .split(',')
            .any(|part| part.trim().eq_ignore_ascii_case("no-store"))
    }) && headers.vary.as_deref().map(str::trim) != Some("*")
}

fn retry_time(headers: &Headers, status: u16, message: &str, now: u64) -> Option<u64> {
    if !matches!(status, 403 | 429) {
        return None;
    }
    let message = message.to_ascii_lowercase();
    let secondary = message.contains("secondary rate limit") || message.contains("abuse detection");
    let exhausted = headers.remaining == Some(0);
    let primary = !secondary && (exhausted || message.contains("rate limit exceeded"));
    let permission = [
        "permission",
        "resource not accessible",
        "forbidden",
        "allow list",
        "allowlist",
    ]
    .iter()
    .any(|hint| message.contains(hint));
    if status != 429
        && !secondary
        && !message.contains("rate limit exceeded")
        && (permission || !exhausted && headers.retry_after.is_none())
    {
        return None;
    }
    let reset = (primary || exhausted).then_some(headers.reset_at).flatten();
    Some(
        headers
            .retry_after
            .max(reset)
            .unwrap_or(now.saturating_add(DEFAULT_THROTTLE))
            .max(now),
    )
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckError {
    Transport(String),
    Http(u16, String),
    Invalid(String),
    Throttled { retry_at: u64 },
}

impl CheckError {
    pub(crate) fn transient(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::Http(500..=599, _))
    }
}

struct CachedRelease {
    offer: Option<Offer>,
    etag: Option<String>,
    last_modified: Option<String>,
    validated_at: u64,
}

pub(crate) enum Resolution {
    Checked(Result<Option<Offer>, CheckError>),
    RetryAt(u64),
}

#[derive(Default)]
pub(crate) struct ReleasePolicy {
    cache: Option<CachedRelease>,
    throttle: Option<u64>,
}

impl ReleasePolicy {
    pub(crate) fn validator(&mut self, now: u64) -> Option<Validator> {
        if self
            .cache
            .as_ref()
            .is_some_and(|entry| now.saturating_sub(entry.validated_at) >= CACHE_LIFETIME)
        {
            self.cache = None;
        }
        let entry = self.cache.as_ref()?;
        entry
            .etag
            .clone()
            .map(Validator::Etag)
            .or_else(|| entry.last_modified.clone().map(Validator::LastModified))
    }

    pub(crate) fn throttle_deadline(&self) -> Option<u64> {
        self.throttle
    }

    pub(crate) fn expire_throttle(&mut self, now: u64) {
        if self.throttle.is_some_and(|deadline| deadline <= now) {
            self.throttle = None;
        }
    }

    pub(crate) fn throttle(&self, now: u64) -> Option<u64> {
        self.throttle.filter(|retry_at| *retry_at > now)
    }

    pub(crate) fn resolve(
        &mut self,
        current: &str,
        notice: Option<&[&str]>,
        response: Response,
        validator_sent: bool,
        retried: bool,
        now: u64,
    ) -> Resolution {
        let Response {
            status,
            headers,
            release,
            message,
        } = response;
        if matches!(status, 401 | 403 | 404 | 410) {
            self.cache = None;
        }
        if let Some(retry_at) = retry_time(&headers, status, &message, now) {
            self.throttle = Some(retry_at);
            return if !retried && retry_at - now <= SHORT_RETRY {
                Resolution::RetryAt(retry_at)
            } else {
                Resolution::Checked(Err(CheckError::Throttled { retry_at }))
            };
        }
        Resolution::Checked(match status {
            200 => {
                self.cache = None;
                let result = release
                    .ok_or_else(|| {
                        CheckError::Invalid("GitHub returned invalid release metadata.".into())
                    })
                    .and_then(|release| match notice {
                        Some(files) => select_notice(current, files, release),
                        None => select_offer(current, release),
                    });
                // Files can join a release later. A notice without an offer keeps no validator,
                // so the next check reads the release again.
                if let Ok(offer) = &result
                    && (offer.is_some() || notice.is_none())
                {
                    self.store(offer.clone(), headers, now);
                }
                result
            }
            304 if validator_sent => {
                if let Some(entry) = self.cache.take() {
                    let offer = entry.offer;
                    let headers = Headers {
                        etag: clean(headers.etag).or(entry.etag),
                        last_modified: clean(headers.last_modified).or(entry.last_modified),
                        ..headers
                    };
                    self.store(offer.clone(), headers, now);
                    Ok(offer)
                } else {
                    Err(unexpected_not_modified())
                }
            }
            304 => Err(unexpected_not_modified()),
            _ => Err(CheckError::Http(status, message)),
        })
    }

    fn store(&mut self, offer: Option<Offer>, headers: Headers, now: u64) {
        let storable = storable(&headers);
        let etag = clean(headers.etag);
        let last_modified = clean(headers.last_modified);
        if storable && (etag.is_some() || last_modified.is_some()) {
            self.cache = Some(CachedRelease {
                offer,
                etag,
                last_modified,
                validated_at: now,
            });
        }
    }
}

fn unexpected_not_modified() -> CheckError {
    CheckError::Invalid("GitHub returned 304 without a cached release.".into())
}

fn clean(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

pub(crate) fn version_components(raw: &str) -> Option<Vec<u64>> {
    let version = display_version(raw);
    let base = version.split(['-', '+']).next()?;
    base.split('.')
        .map(|part| {
            (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        })
        .collect()
}

fn display_version(raw: &str) -> &str {
    let value = raw.trim();
    value.strip_prefix(['v', 'V']).unwrap_or(value)
}

fn compare_versions(current: &str, release: &str) -> Result<Ordering, CheckError> {
    let components = |version: &str| {
        version_components(version)
            .ok_or_else(|| CheckError::Invalid(format!("Invalid software version: {version}")))
    };
    let mut current = components(current)?;
    let mut release = components(release)?;
    let width = current.len().max(release.len());
    current.resize(width, 0);
    release.resize(width, 0);
    Ok(release.cmp(&current))
}

pub(crate) fn select_offer(current: &str, release: Release) -> Result<Option<Offer>, CheckError> {
    if release.draft
        || release.prerelease
        || compare_versions(current, &release.tag)? != Ordering::Greater
    {
        return Ok(None);
    }
    let dmg = release
        .assets
        .iter()
        .find(|asset| suffix(asset, ".dmg"))
        .ok_or_else(|| CheckError::Invalid("The release has no macOS disk image.".into()))?;
    let checksum_name = format!("{}.sha256.txt", dmg.name);
    let checksum = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(&checksum_name))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|asset| suffix(asset, ".sha256.txt"))
        })
        .ok_or_else(|| CheckError::Invalid("The release has no SHA-256 checksum.".into()))?;
    if !valid_asset(dmg, DMG_LIMIT)
        || !valid_asset(checksum, CHECKSUM_LIMIT)
        || !valid_release_url(&release.url, "tag/")
    {
        return Err(CheckError::Invalid(
            "The release includes an invalid asset or release URL.".into(),
        ));
    }
    let version = display_version(&release.tag).to_owned();
    Ok(Some(Offer {
        name: clean(release.name).unwrap_or_else(|| version.clone()),
        notes: clean(release.notes),
        version,
        url: release.url,
        dmg: dmg.clone(),
        checksum: checksum.clone(),
    }))
}

/// An offer that only says that a newer version exists, for an install that
/// the app cannot replace. It holds no asset. `files` are the name parts of the
/// files for this system: a release without one is not offered.
pub(crate) fn select_notice(
    current: &str,
    files: &[&str],
    release: Release,
) -> Result<Option<Offer>, CheckError> {
    if release.draft
        || release.prerelease
        || compare_versions(current, &release.tag)? != Ordering::Greater
        || !release
            .assets
            .iter()
            .any(|asset| files.iter().any(|part| asset.name.contains(part)))
    {
        return Ok(None);
    }
    if !valid_release_url(&release.url, "tag/") {
        return Err(CheckError::Invalid(
            "The release has an invalid release URL.".into(),
        ));
    }
    let version = display_version(&release.tag).to_owned();
    let none = || Asset {
        name: String::new(),
        url: String::new(),
        size: 0,
    };
    Ok(Some(Offer {
        name: clean(release.name).unwrap_or_else(|| version.clone()),
        notes: clean(release.notes),
        version,
        url: release.url,
        dmg: none(),
        checksum: none(),
    }))
}

fn suffix(asset: &Asset, suffix: &str) -> bool {
    asset.name.to_ascii_lowercase().ends_with(suffix)
}

fn valid_asset(asset: &Asset, limit: u64) -> bool {
    (1..=limit).contains(&asset.size)
        && (1..=255).contains(&asset.name.len())
        && !asset.name.contains(['/', '\\'])
        && !asset.name.chars().any(char::is_control)
        && valid_release_url(&asset.url, "download/")
}

fn valid_release_url(url: &str, kind: &str) -> bool {
    if url.len() > 4096 {
        return false;
    }
    url.strip_prefix(REPOSITORY)
        .and_then(|path| path.strip_prefix(kind))
        .is_some_and(|path| {
            !path.is_empty()
                && !path.contains(['?', '#', '\\'])
                && !path.chars().any(|ch| ch.is_control() || ch.is_whitespace())
        })
}
