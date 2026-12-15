use gh_rust_github_core::json::{Value, parse};
use gh_rust_github_core::reads::{CacheHeaders, LimitKind, RateLimit, ReadKind, Response};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) fn response(
    status: u16, request: ReadKind, headers: &[u8], body: &[u8], now: u64, wall: u64,
) -> Option<Response> {
    let mut fields = BTreeMap::new();
    for field in std::str::from_utf8(headers).ok()?.lines() {
        let (name, value) = field.split_once(':')?;
        if fields.len() == 64
            || name.is_empty()
            || !name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'))
            || value.bytes().any(|byte| byte < b' ' || byte == 127)
            || fields.insert(name, value.trim()).is_some()
        {
            return None;
        }
    }
    let field = |name| fields.get(name).copied();
    let seconds = |name| field(name).and_then(|value| value.parse::<u64>().ok());
    let exhausted = field("x-ratelimit-remaining") == Some("0");
    let retry = seconds("retry-after").map(|delay| delay.saturating_mul(1000));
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

// Match GitHubRateLimitClassifier's precedence before using quota headers.
fn http_limit(status: u16, body: &[u8], exhausted: bool, has_retry: bool) -> Option<LimitKind> {
    let text = api_error_text(body);
    if let Some(kind) = message_limit(&text) {
        return Some(kind);
    }
    if status == 403 && ["permission", "resource not accessible", "forbidden", "allow list", "allowlist"]
        .iter().any(|marker| text.contains(marker))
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
        let json = parse(body, super::MAX_BODY).ok()?;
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
        ].into_iter().flatten() {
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
    let json = parse(body, super::MAX_BODY).ok()?;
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
