//! The rule for what the app may hand to a browser.

/// An `http` or `https` address with a host and no user name or password. Only
/// `parse` makes one, so no platform adapter can open anything else.
#[derive(Debug, PartialEq)]
pub struct WebUrl(String);

impl WebUrl {
    pub fn parse(text: &str) -> Option<Self> {
        argument(cfg!(target_os = "macos"), text).map(Self)
    }

    /// What the adapter hands to the system, as one argument and never through a
    /// shell. macOS gets the text as it is. Linux and Windows get only the
    /// characters of RFC 3986, because a browser command line quotes the address
    /// and a `"` in it would add switches.
    pub fn argument(&self) -> &str {
        &self.0
    }
}

fn argument(macos: bool, text: &str) -> Option<String> {
    let (scheme, rest) = text.split_once("://")?;
    let web = ["https", "http"]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed));
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if !web {
        None
    } else if macos {
        is_authority(authority).then(|| text.to_owned())
    } else {
        is_plain_authority(authority).then(|| {
            format!(
                "{}://{authority}{}",
                scheme.to_ascii_lowercase(),
                encode(tail)
            )
        })
    }
}

/// An ASCII name, or an IPv6 address in brackets, with an optional port.
fn is_plain_authority(authority: &str) -> bool {
    let (host, port, allowed): (_, _, fn(u8) -> bool) = match authority.strip_prefix('[') {
        Some(literal) => match literal.split_once(']') {
            Some((host, after)) if after.is_empty() || after.starts_with(':') => {
                (host, after.get(1..).unwrap_or_default(), |c| {
                    c.is_ascii_hexdigit() || b":.".contains(&c)
                })
            }
            _ => return false,
        },
        None => {
            let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
            (host, port, |c| {
                c.is_ascii_alphanumeric() || b"-._".contains(&c)
            })
        }
    };
    !host.is_empty() && host.bytes().all(allowed) && port.bytes().all(|c| c.is_ascii_digit())
}

/// Percent-encodes each byte that an address cannot hold. An escape stays.
fn encode(tail: &str) -> String {
    let bytes = tail.as_bytes();
    let mut encoded = String::with_capacity(bytes.len());
    for (index, &byte) in bytes.iter().enumerate() {
        let escape = byte == b'%'
            && bytes
                .get(index + 1..index + 3)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit));
        if escape || byte.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&'()*+,;=".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// The hosts that macOS takes. Its adapter has its own check too. User
/// information has an `@`, which no host has.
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
            assert_eq!(argument(true, text).as_deref(), Some(text));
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
            assert_eq!(argument(true, text), None, "{text:?}");
            assert_eq!(argument(false, text), None, "{text:?}");
        }
    }

    #[test]
    fn other_systems_get_only_the_characters_of_an_address() {
        for (text, safe) in [
            (
                "HTTPS://GitHub.com:8/a-b_c.d~e?f=1&g=%2F#[h]",
                "https://GitHub.com:8/a-b_c.d~e?f=1&g=%2F#[h]",
            ),
            ("https://[::ffff:1.2.3.4]:8", "https://[::ffff:1.2.3.4]:8"),
            (
                "http://xn--bcher-kva.example:",
                "http://xn--bcher-kva.example:",
            ),
            ("https://e.test/\" --flag", "https://e.test/%22%20--flag"),
            ("https://e.test?\"", "https://e.test?%22"),
            ("https://e.test#\"", "https://e.test#%22"),
            ("https://e.test/%", "https://e.test/%25"),
            ("https://e.test/%2", "https://e.test/%252"),
            ("https://e.test/%zz%%41", "https://e.test/%25zz%25%41"),
        ] {
            assert_eq!(argument(false, text).as_deref(), Some(safe), "{text:?}");
        }
        for (character, escape) in [
            ('"', "%22"),
            (' ', "%20"),
            ('\0', "%00"),
            ('\t', "%09"),
            ('\n', "%0A"),
            ('\r', "%0D"),
            ('\u{1f}', "%1F"),
            ('\u{7f}', "%7F"),
            ('\\', "%5C"),
            ('<', "%3C"),
            ('>', "%3E"),
            ('^', "%5E"),
            ('`', "%60"),
            ('{', "%7B"),
            ('|', "%7C"),
            ('}', "%7D"),
            ('é', "%C3%A9"),
            ('\u{3002}', "%E3%80%82"),
            ('\u{200b}', "%E2%80%8B"),
        ] {
            let tail = format!("https://e.test/a{character}b");
            let safe = format!("https://e.test/a{escape}b");
            assert_eq!(argument(false, &tail), Some(safe), "{character:?}");
            for host in [
                format!("https://e{character}.test/"),
                format!("https://[::1{character}]/"),
                format!("https://e.test:8{character}/"),
            ] {
                assert_eq!(argument(false, &host), None, "{host:?}");
            }
        }
        for host in [
            "e%41.test",
            "e!.test",
            "e$.test",
            "e'.test",
            "e~.test",
            "bücher.example",
            "[::1%25en0]",
            "[v1.a]",
        ] {
            assert_eq!(argument(false, &format!("https://{host}/")), None, "{host}");
        }
    }
}
