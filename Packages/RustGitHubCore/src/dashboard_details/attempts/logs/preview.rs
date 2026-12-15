use super::{JobLogError, JobLogPreview, JobLogTruncation, MAX_BODY_BYTES, MAX_LINES};
use std::ops::Range;

pub(super) fn allowed_storage_url(location: &str) -> Option<&str> {
    let (scheme, address) = location.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https")
        || location.contains(['#', '\\'])
        || location
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return None;
    }
    let (authority, resource) = address.split_once('/')?;
    let (_, query) = resource.split_once('?')?;
    if query.is_empty() || authority.contains('@') || !encoded_resource(resource) {
        return None;
    }

    let host = match authority.split_once(':') {
        Some((host, port))
            if port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>() == Ok(443) =>
        {
            host
        }
        Some(_) => return None,
        None => authority,
    };
    let host = host.to_ascii_lowercase();
    if host == "results-receiver.actions.githubusercontent.com" {
        return Some(location);
    }
    let shard = host
        .strip_prefix("productionresultssa")?
        .strip_suffix(".blob.core.windows.net")?;
    let shard_number: u8 = shard.parse().ok()?;
    if shard == shard_number.to_string() && matches!(shard_number, 0..=19 | 30..=49 | 100..=199) {
        Some(location)
    } else {
        None
    }
}

// Keep the signed path and query in their existing wire representation.
fn encoded_resource(resource: &str) -> bool {
    let mut bytes = resource.bytes();
    while let Some(byte) = bytes.next() {
        match byte {
            b'%' => {
                if !(0..2).all(|_| bytes.next().is_some_and(|byte| byte.is_ascii_hexdigit())) {
                    return false;
                }
            }
            b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+'
            | b',' | b';' | b'=' | b':' | b'@' | b'/' | b'?' => {}
            byte if byte.is_ascii_alphanumeric() => {}
            _ => return false,
        }
    }
    true
}

pub(super) fn preview(
    bytes: &[u8],
    mime_type: Option<&str>,
    body_truncated: bool,
) -> Result<JobLogPreview, JobLogError> {
    let retained = &bytes[..bytes.len().min(MAX_BODY_BYTES)];
    if retained.is_empty()
        || retained.contains(&0)
        || mime_type.is_some_and(|mime| {
            !mime.eq_ignore_ascii_case("text/plain")
                && !mime.eq_ignore_ascii_case("application/octet-stream")
        })
    {
        return Err(JobLogError::Unavailable);
    }
    let text = String::from_utf8_lossy(retained);
    if body_truncated || bytes.len() > MAX_BODY_BYTES {
        let end = newlines(&text)
            .nth(MAX_LINES - 1)
            .map_or(text.len(), |newline| newline.start);
        return Ok(JobLogPreview {
            text: text[..end].to_owned(),
            truncation: Some(JobLogTruncation::Beginning),
        });
    }

    // Treat a final newline as a terminator. Keep it when the whole preview fits.
    let content_end = newlines(&text)
        .next_back()
        .filter(|newline| newline.end == text.len())
        .map_or(text.len(), |newline| newline.start);
    if let Some(newline) = newlines(&text[..content_end]).nth_back(MAX_LINES - 1) {
        Ok(JobLogPreview {
            text: text[newline.end..content_end].to_owned(),
            truncation: Some(JobLogTruncation::End),
        })
    } else {
        Ok(JobLogPreview {
            text: text.into_owned(),
            truncation: None,
        })
    }
}

fn newlines(text: &str) -> impl DoubleEndedIterator<Item = Range<usize>> + '_ {
    let bytes = text.as_bytes();
    text.char_indices().filter_map(move |(start, character)| {
        let length = match character {
            '\r' if bytes.get(start + 1) == Some(&b'\n') => 2,
            '\n' if start > 0 && bytes[start - 1] == b'\r' => return None,
            '\n' | '\r' | '\u{000b}' | '\u{000c}' | '\u{0085}' | '\u{2028}' | '\u{2029}' => {
                character.len_utf8()
            }
            _ => return None,
        };
        Some(start..start + length)
    })
}
