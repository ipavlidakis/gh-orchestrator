use gh_rust_github_core::denial::Denial;
use gh_rust_github_core::json::{Value, parse};
use gh_rust_github_core::reads::{CacheHeaders, LimitKind, RateLimit, ReadKind, Response};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

/// Classifies a response that the caller has already checked against its read's own limit.
pub(super) fn response(
    status: u16,
    request: ReadKind,
    headers: &[u8],
    body: &[u8],
    now: u64,
    wall: u64,
) -> Option<Response> {
    let mut fields = BTreeMap::new();
    for field in std::str::from_utf8(headers).ok()?.lines() {
        let (name, value) = field.split_once(':')?;
        if fields.len() == 64
            || name.is_empty()
            || !name
                .bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
            || value.bytes().any(|byte| byte < b' ' || byte == 127)
            || fields.insert(name, value.trim()).is_some()
        {
            return None;
        }
    }
    let field = |name| fields.get(name).copied();
    let seconds = |name| field(name).and_then(|value| value.parse::<u64>().ok());
    let exhausted = field("x-ratelimit-remaining") == Some("0");
    let retry = field("retry-after").and_then(|value| retry_delay(value, wall));
    let kind = match status {
        200 if request == ReadKind::GraphQl => graphql_limit(body),
        403 | 429 => http_limit(status, body, exhausted, retry.is_some()),
        _ => None,
    };
    let rate_limit = kind.map(|kind| {
        let reset = seconds("x-ratelimit-reset")
            .filter(|_| exhausted || kind == LimitKind::Primary)
            .map(|epoch| epoch.saturating_mul(1000).saturating_sub(wall));
        let delay = reset.into_iter().chain(retry).max().unwrap_or(60_000);
        RateLimit {
            kind,
            status,
            resource: field("x-ratelimit-resource").map(str::to_owned),
            retry_at: Duration::from_millis(now.saturating_add(delay)),
        }
    });
    Some(Response {
        status,
        body: body.to_vec(),
        cache: CacheHeaders {
            etag: field("etag").map(str::to_owned),
            last_modified: field("last-modified").map(str::to_owned),
            cache_control: field("cache-control").map(str::to_owned),
            vary: field("vary").map(str::to_owned),
        },
        rate_limit,
    })
}

/// The organization policy behind a 403, when GitHub states it.
pub(super) fn denial(headers: &[u8], body: &[u8]) -> Option<Denial> {
    let sso = std::str::from_utf8(headers)
        .ok()?
        .lines()
        .find_map(|field| field.strip_prefix("x-github-sso:"));
    Denial::from_rest(sso, body, super::MAX_BODY)
}

/// GitHub's support reference for a response, when it is a short hexadecimal token.
pub(super) fn request_id(headers: &[u8]) -> Option<Arc<[u8]>> {
    let id = std::str::from_utf8(headers)
        .ok()?
        .lines()
        .find_map(|field| field.strip_prefix("x-github-request-id:"))?
        .trim();
    ((1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b':'))
    .then(|| Arc::from(id.as_bytes()))
}

fn retry_delay(value: &str, wall: u64) -> Option<u64> {
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(seconds.saturating_mul(1000));
    }
    let mut fields = value.split(' ');
    let weekday = fields.next()?;
    let day = fields.next()?;
    let month = fields.next()?;
    let year = fields.next()?;
    let time = fields.next()?;
    if fields.next()? != "GMT"
        || fields.next().is_some()
        || !["Mon,", "Tue,", "Wed,", "Thu,", "Fri,", "Sat,", "Sun,"].contains(&weekday)
    {
        return None;
    }
    let number = |part: &str, width| {
        if part.len() != width || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    let year = number(year, 4)?;
    let day = number(day, 2)?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|name| *name == month)?;
    let mut clock = time.split(':');
    let hours = number(clock.next()?, 2)?;
    let minutes = number(clock.next()?, 2)?;
    let seconds = number(clock.next()?, 2)?;
    if year == 0 || hours > 23 || minutes > 59 || seconds > 59 || clock.next().is_some() {
        return None;
    }
    let before_year = |year: u64| {
        let previous = year - 1;
        previous * 365 + previous / 4 - previous / 100 + previous / 400
    };
    let leap = before_year(year + 1) - before_year(year) == 366;
    let february = 28 + u64::from(leap);
    let months = [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=months[month]).contains(&day) {
        return None;
    }
    let ordinal = before_year(year) + months[..month].iter().sum::<u64>() + day - 1;
    if ordinal < before_year(1970) {
        return Some(0);
    }
    let epoch_seconds =
        (ordinal - before_year(1970)) * 86_400 + hours * 3600 + minutes * 60 + seconds;
    Some((epoch_seconds * 1000).saturating_sub(wall))
}

// Match GitHubRateLimitClassifier's precedence before using quota headers.
fn http_limit(status: u16, body: &[u8], exhausted: bool, has_retry: bool) -> Option<LimitKind> {
    let text = api_error_text(body);
    if let Some(kind) = message_limit(&text) {
        return Some(kind);
    }
    if status == 403
        && [
            "permission",
            "resource not accessible",
            "forbidden",
            "allow list",
            "allowlist",
        ]
        .iter()
        .any(|marker| text.contains(marker))
    {
        return None;
    }
    if exhausted {
        Some(LimitKind::Primary)
    } else if status == 429 || has_retry {
        Some(LimitKind::Secondary)
    } else {
        None
    }
}

fn message_limit(text: &str) -> Option<LimitKind> {
    if text.contains("secondary rate limit") || text.contains("abuse detection") {
        Some(LimitKind::Secondary)
    } else if text.contains("rate limit exceeded") {
        Some(LimitKind::Primary)
    } else {
        None
    }
}

// Swift prefers decoded envelope messages to the raw UTF-8 body. Keys and
// unrelated fields in a well-formed envelope must not affect classification.
fn api_error_text(body: &[u8]) -> String {
    let envelope = || {
        let json = parse(body, super::MAX_LARGE_BODY).ok()?;
        json.as_object()?;
        let mut errors = Vec::new();
        if let Some(items) = json.get("errors").filter(|value| !value.is_null()) {
            for item in items.as_array()? {
                item.as_object()?;
                errors.extend(optional_message(item.get("message"))?);
            }
        }
        let errors = errors.join(" ");
        let mut messages = Vec::new();
        for value in [
            optional_message(json.get("message"))?,
            optional_message(json.get("error_description"))?,
            Some(errors.as_str()),
        ]
        .into_iter()
        .flatten()
        {
            let value = value.trim().to_lowercase();
            if !value.is_empty() && !messages.contains(&value) {
                messages.push(value);
            }
        }
        (!messages.is_empty()).then(|| messages.join(" "))
    };
    envelope().unwrap_or_else(|| String::from_utf8_lossy(body).to_lowercase())
}

fn optional_message(value: Option<&Value>) -> Option<Option<&str>> {
    match value {
        Some(value) if !value.is_null() => value.as_str().map(Some),
        _ => Some(None),
    }
}

fn graphql_limit(body: &[u8]) -> Option<LimitKind> {
    let json = parse(body, super::MAX_LARGE_BODY).ok()?;
    let errors = json.get("errors")?.as_array()?;
    let mut primary = false;
    let mut secondary = false;
    let mut messages = Vec::new();
    for error in errors {
        error.as_object()?;
        let extensions = error.get("extensions").filter(|value| !value.is_null());
        if let Some(extensions) = extensions {
            extensions.as_object()?;
        }
        let codes = [
            error.get("type"),
            extensions.and_then(|value| value.get("type")),
            extensions.and_then(|value| value.get("code")),
        ];
        for code in codes.into_iter().flatten().filter(|value| !value.is_null()) {
            let code = code.as_str()?;
            secondary |= code.eq_ignore_ascii_case("SECONDARY_RATE_LIMITED");
            primary |= code.eq_ignore_ascii_case("RATE_LIMITED")
                || code.eq_ignore_ascii_case("RATE_LIMIT_EXCEEDED");
        }
        messages.extend(optional_message(error.get("message"))?);
    }
    match message_limit(&messages.join(" ").to_lowercase()) {
        Some(LimitKind::Secondary) => secondary = true,
        Some(LimitKind::Primary) => primary = true,
        None => {}
    }
    if secondary {
        Some(LimitKind::Secondary)
    } else if primary {
        Some(LimitKind::Primary)
    } else {
        None
    }
}
