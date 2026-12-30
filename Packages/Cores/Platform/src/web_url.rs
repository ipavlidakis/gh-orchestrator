//! The rule for what the app may hand to a browser.

/// An `http` or `https` address with a host and no user name or password. Only
/// `parse` makes one, so no platform adapter can open anything else.
#[derive(Debug, PartialEq)]
pub struct WebUrl(String);

impl WebUrl {
    /// The text stays as it is. After the host, any character passes, as on
    /// macOS. An adapter must hand it on as one argument, never through a shell.
    pub fn parse(text: &str) -> Option<Self> {
        let (scheme, rest) = text.split_once("://")?;
        let web = ["https", "http"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed));
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        (web && is_authority(&rest[..end])).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A host with an optional port. User information has an `@`, which no host has.
fn is_authority(authority: &str) -> bool {
    let (host, port) = match authority.strip_prefix('[') {
        Some(literal) => match literal.split_once(']') {
            Some((host, "")) => (host, ""),
            Some((host, after)) => match after.strip_prefix(':') {
                Some(port) => (host, port),
                None => return false,
            },
            None => return false,
        },
        None => authority.split_once(':').unwrap_or((authority, "")),
    };
    let literal = authority.starts_with('[');
    // Full-width and small forms of @ / \ ? # : that a browser reads as those.
    let disguised = "＠／＼？＃：﹫﹖﹟﹨﹕";
    let allowed = |c: char| {
        !c.is_ascii() && !c.is_control() && !c.is_whitespace() && !disguised.contains(c)
            || c.is_ascii_alphanumeric()
            || "-._~%!$&'()*+,;=".contains(c)
            || literal && c == ':'
    };
    // `%` starts an escape of two hex digits.
    let escaped = literal
        || host
            .split('%')
            .skip(1)
            .all(|after| after.len() >= 2 && after.bytes().take(2).all(|c| c.is_ascii_hexdigit()));
    !host.is_empty()
        && escaped
        && host.chars().all(allowed)
        && port.bytes().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_with_a_host_and_no_user_pass() {
        for text in [
            "https://github.com/a?b=1#c",
            "HTTPS://GitHub.com/a",
            "Http://x",
            "http://x:8080",
            "http://x:",
            "https://[::1]:8/a",
            "https://bücher.example/ü",
            "https://github.com/@a",
            "https://github.com?mail=a@b",
            "https://github.com/a b\\c\n\u{1}",
        ] {
            assert_eq!(WebUrl::parse(text).unwrap().as_str(), text);
        }
        for text in [
            "",
            "javascript:alert(1)",
            "javascript://github.com/%0Aalert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "file://localhost/etc/passwd",
            "mailto:a@e.test",
            "github.com/a",
            "//github.com/a",
            "/a",
            "https:github.com",
            "https:/github.com",
            "https://",
            "https:///a",
            "https://:443/a",
            "https://user@github.com",
            "https://user:secret@github.com",
            "https://@github.com",
            "https://github.com\\@evil.example",
            "https://evil.example\\github.com",
            "https:\\\\github.com",
            "https://git hub.com",
            "https://github.com\u{1}",
            "https://git\nhub.com",
            "https://github.com\0",
            "https://\u{a0}github.com",
            " https://github.com",
            "https://[::1",
            "https://[]/a",
            "https://[::1]x",
            "https://github.com:abc",
            "https://github.com%",
            "https://git%zzhub.com",
            "https://github.com＠evil.example",
            "https://github.com／evil.example",
        ] {
            assert_eq!(WebUrl::parse(text), None, "{text:?}");
        }
    }
}
