//! The text conversions that the Swift host does with Foundation, on the inputs that its tests list.

mod order;
pub(crate) use order::canonical;

use crate::dashboard::parse_instant;
use gh_rust_backend_bridge::host::HostPlatform;
use serde_json::json;
use std::cmp::Ordering;

pub(crate) struct Foundation;

impl HostPlatform for Foundation {
    /// `ISO8601DateFormatter`, which keeps milliseconds.
    fn instant(&self, value: &str) -> Option<(i64, u32)> {
        // Nines after the point would round a sum with the fraction up to the next second.
        let fraction = value.get(19..).and_then(|rest| rest.strip_prefix('.'));
        let digits = fraction.map_or("", |rest| {
            let end = rest.find(|c: char| !c.is_ascii_digit());
            &rest[..end.unwrap_or(rest.len())]
        });
        let millis: u32 = format!("{digits:0<3}")[..3].parse().ok()?;
        let whole = match fraction {
            Some(rest) => format!("{}{}", &value[..19], &rest[digits.len()..]),
            None => value.to_owned(),
        };
        parse_instant(value)?;
        let seconds = parse_instant(&whole)? as i64;
        Some((seconds, millis * 1_000_000))
    }

    /// The bridge fails a whole read for a URL that has no conversion, so a refused one is empty
    /// instead. Only check details ask for it, and they leave an empty link out.
    /// ponytail: a later read that needs a URL, such as a write receipt, must reject an empty one.
    fn url(&self, value: &str) -> Option<String> {
        Some(url(value).unwrap_or_default())
    }

    fn url_parts(&self, value: &str) -> Option<String> {
        let url = Url::parse(value)?;
        let port = match url.port {
            Some(port) => Some(port.parse::<u16>().ok()?),
            None => None,
        };
        let mut parts = json!({
            "hasUserInfo": url.user.is_some(),
            "path": decoded(&url.path),
            "encodedPath": url.path,
        });
        if let Some(scheme) = url.scheme {
            parts["scheme"] = scheme.into();
        }
        // The bridge trusts a `github.com` host. It gets none where parsers can disagree about it.
        if let Some(host) = url.host.map(|host| decoded(&host))
            && url.user.is_none()
            && plain_name(&host)
        {
            parts["host"] = host.into();
        }
        if let Some(port) = port {
            parts["port"] = port.into();
        }
        Some(parts.to_string())
    }

    fn repository_order(&self, left: &str, right: &str) -> Ordering {
        gh_platform::compare_repository_names(left, right)
    }

    fn name_order(&self, left: &str, right: &str) -> Ordering {
        order::names(left, right)
    }

    fn name_key(&self, value: &str) -> String {
        order::key(value)
    }

    fn same_job_name(&self, left: &str, right: &str) -> bool {
        order::key(left) == order::key(right)
    }

    fn canonical_name(&self, value: &str) -> String {
        order::canonical(value)
    }
}

/// An ASCII host name that every parser reads as written: not an address and not punycode.
fn plain_name(host: &str) -> bool {
    let labels = host.strip_suffix('.').unwrap_or(host);
    host.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        && !labels
            .rsplit('.')
            .next()
            .is_some_and(|last| last.starts_with(|c: char| c.is_ascii_digit()))
        && !labels
            .split('.')
            .any(|label| label.to_ascii_lowercase().starts_with("xn--"))
}

/// `URL(string:)?.absoluteString`.
pub(crate) fn url(value: &str) -> Option<String> {
    let url = Url::parse(value)?;
    let mut text = String::new();
    if let Some(scheme) = url.scheme {
        text = format!("{scheme}:");
    }
    if let Some(host) = &url.host {
        text.push_str("//");
        if let Some(user) = &url.user {
            text = text + user + "@";
        }
        text.push_str(host);
        if url.colon {
            text = text + ":" + url.port.unwrap_or_default();
        }
    }
    text.push_str(&url.path);
    if let Some(query) = url.query {
        text = text + "?" + &query;
    }
    if let Some(fragment) = url.fragment {
        text = text + "#" + &fragment;
    }
    Some(text)
}

/// The encoded components of a non-empty string that Foundation accepts.
struct Url<'a> {
    scheme: Option<&'a str>,
    user: Option<String>,
    /// Present, possibly empty, when the string has an authority.
    host: Option<String>,
    colon: bool,
    port: Option<&'a str>,
    path: String,
    query: Option<String>,
    fragment: Option<String>,
}

impl<'a> Url<'a> {
    fn parse(value: &'a str) -> Option<Self> {
        if value.is_empty() {
            return None;
        }
        let (rest, fragment) = split(value, '#');
        let (rest, query) = split(rest, '?');
        let (scheme, rest) = match rest.find([':', '/']) {
            Some(at) if at > 0 && rest[at..].starts_with(':') => {
                let scheme = &rest[..at];
                let letters = scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
                if !letters || !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) {
                    return None;
                }
                (Some(scheme), &rest[at + 1..])
            }
            _ => (None, rest),
        };
        let (authority, path) = match rest.strip_prefix("//") {
            Some(rest) => {
                let end = rest.find('/').unwrap_or(rest.len());
                (Some(&rest[..end]), &rest[end..])
            }
            None => (None, rest),
        };
        let (mut user, mut host, mut colon, mut port) = (None, None, false, None);
        if let Some(authority) = authority {
            let mut address = authority;
            if let Some((name, after)) = authority.rsplit_once('@') {
                // The user and the password are two components, and neither holds a `:`.
                let (name, password) = split(name, ':');
                let mut both = encoded(name, "");
                if let Some(password) = password {
                    both = both + ":" + &encoded(password, "");
                }
                user = Some(both);
                address = after;
            }
            let (name, after) = match address.strip_prefix('[') {
                Some(literal) => {
                    let end = literal.find(']')?;
                    let inside = &literal[..end];
                    if !inside
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() || b":.".contains(&b))
                    {
                        return None;
                    }
                    address.split_at(end + 2)
                }
                None => {
                    let (name, after) =
                        address.split_at(address.find(':').unwrap_or(address.len()));
                    // ponytail: no punycode, so a host name outside ASCII is refused.
                    if !valid(name, "") {
                        return None;
                    }
                    (name, after)
                }
            };
            if !after.is_empty() {
                let digits = after.strip_prefix(':')?;
                if !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                colon = true;
                port = Some(digits).filter(|digits| !digits.is_empty());
            }
            host = Some(name.to_owned());
        }
        Some(Self {
            scheme,
            user,
            host,
            colon,
            port,
            path: encoded(path, ":@/"),
            query: query.map(|query| encoded(query, ":@/?")),
            fragment: fragment.map(|fragment| encoded(fragment, ":@/?")),
        })
    }
}

fn split(value: &str, separator: char) -> (&str, Option<&str>) {
    value
        .split_once(separator)
        .map_or((value, None), |(before, after)| (before, Some(after)))
}

fn allowed(byte: u8, extra: &str) -> bool {
    byte.is_ascii_alphanumeric()
        || b"-._~!$&'()*+,;=".contains(&byte)
        || extra.as_bytes().contains(&byte)
}

fn escape(bytes: &[u8]) -> Option<u8> {
    match bytes {
        [b'%', high, low, ..] => {
            let digit = |byte: &u8| char::from(*byte).to_digit(16);
            u8::try_from(digit(high)? * 16 + digit(low)?).ok()
        }
        _ => None,
    }
}

fn valid(component: &str, extra: &str) -> bool {
    let bytes = component.as_bytes();
    (0..bytes.len()).all(|at| allowed(bytes[at], extra) || escape(&bytes[at..]).is_some())
}

/// A valid component stays. One invalid byte re-encodes the whole component, its `%` too.
fn encoded(component: &str, extra: &str) -> String {
    if valid(component, extra) {
        return component.to_owned();
    }
    component
        .bytes()
        .map(|byte| match allowed(byte, extra) {
            true => char::from(byte).to_string(),
            false => format!("%{byte:02X}"),
        })
        .collect()
}

/// Empty when the escapes are not UTF-8.
fn decoded(component: &str) -> String {
    let mut bytes = component.as_bytes();
    let mut decoded = Vec::new();
    while let Some(&first) = bytes.first() {
        let (byte, used) = escape(bytes).map_or((first, 1), |byte| (byte, 3));
        decoded.push(byte);
        bytes = &bytes[used..];
    }
    String::from_utf8(decoded).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Sorted by `localizedStandardCompare` on macOS 27.
    #[test]
    fn repositories_sort_as_foundation_sorts_them() {
        let golden: Vec<&str> = include_str!("../tests/fixtures/repository_order.txt")
            .lines()
            .collect();
        assert!(golden.len() > 300);
        let mut sorted = golden.clone();
        sorted.sort();
        sorted.sort_by(|left, right| gh_platform::compare_repository_names(left, right));
        assert_eq!(sorted, golden);
    }

    /// Printed by `URL(string:)` and `URLComponents` on macOS 27.
    #[test]
    fn urls_become_what_foundation_prints() {
        for (input, expected) in [
            (
                "https://github.com/o/r/runs/5",
                "https://github.com/o/r/runs/5",
            ),
            ("HTTPS://GitHub.COM:443/a", "HTTPS://GitHub.COM:443/a"),
            ("https://a.com/x y", "https://a.com/x%20y"),
            ("https://a.com/x%20y", "https://a.com/x%20y"),
            ("https://a.com/x%20y z", "https://a.com/x%2520y%20z"),
            ("https://a.com/100%", "https://a.com/100%25"),
            ("https://a.com/%2", "https://a.com/%252"),
            (
                "https://a.com/ü?q=é#ß",
                "https://a.com/%C3%BC?q=%C3%A9#%C3%9F",
            ),
            (
                "https://a.com/[x]?y=[1]#z#w",
                "https://a.com/%5Bx%5D?y=%5B1%5D#z%23w",
            ),
            (
                "https://a.com/a%20b?q=x y#f%20g",
                "https://a.com/a%20b?q=x%20y#f%20g",
            ),
            ("https://a.com/?a=[%20", "https://a.com/?a=%5B%2520"),
            ("https://us er@a.com/", "https://us%20er@a.com/"),
            (
                "https://user:pw@a.com:8080/p;x=1",
                "https://user:pw@a.com:8080/p;x=1",
            ),
            ("https://@a.com/", "https://@a.com/"),
            ("https://a:b:c@h/", "https://a:b%3Ac@h/"),
            ("https://a.com:/", "https://a.com:/"),
            ("https://a.com:99999/", "https://a.com:99999/"),
            ("https://[::1]:80/a", "https://[::1]:80/a"),
            ("//host/p", "//host/p"),
            ("relative/path", "relative/path"),
            ("mailto:x@y.z", "mailto:x@y.z"),
            ("https:a b", "https:a%20b"),
            ("http://", "http://"),
            ("file:///tmp/a", "file:///tmp/a"),
            ("?q", "?q"),
            ("#f", "#f"),
            (":x", ":x"),
        ] {
            assert_eq!(url(input).as_deref(), Some(expected), "{input}");
        }
        for refused in [
            "",
            "https://a.com:abc/",
            "https://a b.com/",
            "https://a[b.com/",
            "http://[abc/",
            "https://a.com\\x",
            "1a://x",
        ] {
            assert_eq!(url(refused), None, "{refused}");
        }
    }

    #[test]
    fn url_parts_decode_the_path_and_host() {
        let parts = |input| {
            let text = Foundation.url_parts(input)?;
            serde_json::from_str::<Value>(&text).ok()
        };
        assert_eq!(
            parts("https://a.com%41/x%20y"),
            Some(
                json!({"scheme": "https", "host": "a.comA", "hasUserInfo": false,
                "path": "/x y", "encodedPath": "/x%20y"})
            )
        );
        assert_eq!(parts("https://a.com/%FF").unwrap()["path"], "");
        assert_eq!(parts("https://a.com:99999/"), None);
    }

    /// Hostile inputs with what Foundation makes of them on macOS 27. The host may refuse more.
    #[test]
    fn nothing_is_accepted_that_foundation_reads_otherwise() {
        let golden: Value =
            serde_json::from_str(include_str!("../tests/fixtures/foundation_text.json")).unwrap();
        let cases = |name: &str| golden[name].as_array().unwrap().clone();
        let mut accepted = 0;
        for case in cases("urls") {
            let input = case[0].as_str().unwrap();
            if let Some(ours) = url(input) {
                assert_eq!(case[1]["url"], ours.as_str(), "{input:?}");
                accepted += 1;
            }
            if let Some(ours) = Foundation.url_parts(input) {
                let ours: Value = serde_json::from_str(&ours).unwrap();
                let mut theirs = case[1]["parts"].clone();
                if ours.get("host").is_none() {
                    theirs.as_object_mut().unwrap().remove("host");
                }
                assert_eq!(ours, theirs, "{input:?}");
            }
        }
        assert!(accepted > 80, "{accepted}");
        for case in cases("dates") {
            let input = case[0].as_str().unwrap();
            if let Some((seconds, nanos)) = Foundation.instant(input) {
                assert_eq!(case[1], json!([seconds, nanos / 1_000_000]), "{input:?}");
            }
        }
    }

    /// An accent can be part of its letter or follow it. Foundation takes both for one name.
    #[test]
    fn both_forms_of_an_accented_name_are_one_name() {
        assert_eq!(Foundation.canonical_name("Cafe\u{301} CI"), "Caf\u{e9} CI");
        assert_eq!(Foundation.canonical_name("Caf\u{e9} CI"), "Caf\u{e9} CI");
        assert!(Foundation.same_job_name("CAFE\u{301}", "caf\u{e9}"));
        assert_eq!(Foundation.name_key("CAFE\u{301}"), "caf\u{e9}");
        assert!(!Foundation.same_job_name("cafe", "caf\u{e9}"));
    }

    #[test]
    fn instants_keep_milliseconds() {
        let instant = |text| Foundation.instant(text);
        assert_eq!(instant("2026-01-02T03:04:05Z"), Some((1_767_323_045, 0)));
        assert_eq!(
            instant("2026-01-02T03:04:05.1Z"),
            Some((1_767_323_045, 100_000_000))
        );
        assert_eq!(
            instant("2026-01-02T03:04:05.123456Z"),
            Some((1_767_323_045, 123_000_000))
        );
        assert_eq!(instant("2026-01-02t03:04:05z"), None);
        // Printed by `ISO8601DateFormatter` on macOS 27.
        for (text, seconds) in [
            ("2026-01-02T03:04:59Z", Some(1_767_323_099)),
            ("2026-01-02T03:04:60Z", None),
            ("2026-01-02T03:04:99Z", None),
            ("2026-02-29T00:00:00Z", Some(1_772_323_200)),
            ("2024-02-30T00:00:00Z", Some(1_709_251_200)),
            ("2026-04-31T00:00:00Z", Some(1_777_593_600)),
            ("2026-01-32T00:00:00Z", None),
            ("2026-01-02T24:00:01Z", Some(1_767_398_401)),
            ("2026-01-02T25:00:00Z", None),
        ] {
            assert_eq!(instant(text).map(|instant| instant.0), seconds, "{text}");
        }
    }
}
