use gh_rust_github_core::reads::{CacheHeaders, LimitKind, RateLimit, Response};
use std::collections::BTreeMap;
use std::time::Duration;

pub(super) fn response(status: u16, headers: &[u8], body: &[u8], now: u64, wall: u64) -> Option<Response> {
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
    // The signed fixture exercises REST counters and integer Retry-After.
    // The broader GitHub classifier belongs to subsequent feature ports.
    let rate_limit = if matches!(status, 403 | 429) {
        let primary = seconds("x-ratelimit-remaining") == Some(0);
        let reset = seconds("x-ratelimit-reset")
            .filter(|_| primary)
            .map(|epoch| epoch.saturating_mul(1000).saturating_sub(wall));
        let retry = seconds("retry-after").map(|delay| delay.saturating_mul(1000));
        match (reset, retry, primary || status == 429) {
            (None, None, false) => None,
            (reset, retry, _) => Some(RateLimit {
                kind: if primary { LimitKind::Primary } else { LimitKind::Secondary },
                status,
                resource: field("x-ratelimit-resource").map(str::to_owned),
                retry_at: Duration::from_millis(now.saturating_add(match (reset, retry) {
                    (None, None) => 60_000,
                    (reset, retry) => reset.unwrap_or(0).max(retry.unwrap_or(0)),
                })),
            }),
        }
    } else {
        None
    };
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
