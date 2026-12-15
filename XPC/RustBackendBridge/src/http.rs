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
    let exhausted = seconds("x-ratelimit-remaining") == Some(0);
    let retry = seconds("retry-after").map(|delay| delay.saturating_mul(1000));
    let kind = if status == 200 && request == ReadKind::GraphQl {
        graphql_limit(body)
    } else if matches!(status, 403 | 429) && exhausted {
        Some(LimitKind::Primary)
    } else if status == 429 || (status == 403 && retry.is_some()) {
        Some(LimitKind::Secondary)
    } else {
        None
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

// Match the Swift GraphQL envelope branch. The fixture still leaves HTTP-date
// Retry-After and non-200 response message classification to later integration.
fn graphql_limit(body: &[u8]) -> Option<LimitKind> {
    let json = parse(body, super::MAX_BODY).ok()?;
    let errors = json.get("errors")?.as_array()?;
    let mut primary = false;
    let mut secondary = false;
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
        if let Some(message) = error.get("message").filter(|value| !value.is_null()) {
            let message = Value::as_str(message)?.to_ascii_lowercase();
            secondary |= message.contains("secondary rate limit") || message.contains("abuse detection");
            primary |= message.contains("rate limit exceeded");
        }
    }
    if secondary {
        Some(LimitKind::Secondary)
    } else if primary {
        Some(LimitKind::Primary)
    } else {
        None
    }
}
