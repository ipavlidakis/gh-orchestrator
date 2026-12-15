use std::borrow::Cow;

/// Maps the exact Swift UTF-16 task-marker offset back to a byte in the original
/// Markdown. Editing the ASCII marker leaves all other UTF-8 bytes intact.
pub(super) fn set_task(body: &str, offset: i64, checked: bool) -> Option<Cow<'_, str>> {
    let offset = usize::try_from(offset).ok()?;
    if body
        .as_bytes()
        .windows(6)
        .any(|window| window.eq_ignore_ascii_case(b"<input"))
    {
        return None;
    }
    let mut in_comment = false;
    let mut active_fence = None;
    let mut utf16_start = 0;
    let mut byte_start = 0;
    for source in body.split_inclusive(is_line_ending) {
        let line = source.trim_end_matches(is_line_ending);
        if !hidden_by_comment(line, &mut in_comment) {
            let content = block_content(line);
            if let Some((marker, count, tail)) = fence(content) {
                match active_fence {
                    Some((opened, width))
                        if opened == marker
                            && count >= width
                            && tail.trim_matches(is_whitespace).is_empty() =>
                    {
                        active_fence = None
                    }
                    None => active_fence = Some((marker, count)),
                    _ => {}
                }
            } else if active_fence.is_none()
                && let Some(marker) = task_marker(content)
            {
                let column = line.len() - content.len() + marker;
                // Every character in a valid task prefix is ASCII.
                if offset == utf16_start + column {
                    let byte = byte_start + column;
                    let was_checked = body.as_bytes()[byte] != b' ';
                    if was_checked == checked {
                        return Some(Cow::Borrowed(body));
                    }
                    let mut updated = body.to_owned();
                    updated.replace_range(byte..byte + 1, if checked { "x" } else { " " });
                    return Some(Cow::Owned(updated));
                }
            }
        }
        utf16_start += source.encode_utf16().count();
        byte_start += source.len();
        if utf16_start > offset {
            break;
        }
    }
    None
}

pub(super) fn is_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | ' ' | '\u{00a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200b}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

fn is_line_ending(character: char) -> bool {
    matches!(
        character,
        '\r' | '\n' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn hidden_by_comment(mut line: &str, in_comment: &mut bool) -> bool {
    let mut hidden = *in_comment;
    loop {
        let marker = if *in_comment { "-->" } else { "<!--" };
        let Some((_, rest)) = line.split_once(marker) else {
            return hidden;
        };
        hidden = true;
        *in_comment = !*in_comment;
        line = rest;
    }
}

fn block_content(line: &str) -> &str {
    let mut content = line.trim_start_matches([' ', '\t']);
    while let Some(quoted) = content.strip_prefix('>') {
        content = quoted.trim_start_matches([' ', '\t']);
    }
    content
}

fn list_item(content: &str) -> Option<&str> {
    let bytes = content.as_bytes();
    let marker_end = if matches!(bytes.first()?, b'-' | b'+' | b'*') {
        1
    } else {
        let digits = bytes
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if !(1..=9).contains(&digits) || !matches!(bytes.get(digits)?, b'.' | b')') {
            return None;
        }
        digits + 1
    };
    let rest = &content[marker_end..];
    let item = rest.trim_start_matches([' ', '\t']);
    (item.len() < rest.len()).then_some(item)
}

fn fence(content: &str) -> Option<(u8, usize, &str)> {
    let content = list_item(content).unwrap_or(content);
    let marker = *content.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let count = content.bytes().take_while(|byte| *byte == marker).count();
    // ICU's end anchor admits a final VT or FF, but its dot cannot consume it.
    let tail = &content[count..];
    let tail = tail.strip_suffix(['\u{000b}', '\u{000c}']).unwrap_or(tail);
    (count >= 3 && !tail.contains(['\u{000b}', '\u{000c}'])).then_some((marker, count, tail))
}

fn task_marker(content: &str) -> Option<usize> {
    let item = list_item(content)?;
    let [b'[', b' ' | b'x' | b'X', b']', rest @ ..] = item.as_bytes() else {
        return None;
    };
    if matches!(rest, [] | [b'\t' | b' ', ..] | [0x0b | 0x0c]) {
        Some(content.len() - item.len() + 1)
    } else {
        None
    }
}
