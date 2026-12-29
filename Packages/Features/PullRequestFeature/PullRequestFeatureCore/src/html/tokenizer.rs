use super::entities::decode;

pub(super) enum Piece<'a> {
    Text(&'a str),
    Start {
        name: String,
        attributes: Vec<(String, String)>,
    },
    End(String),
    /// A comment, a quoted value or a tag that never ends took the rest.
    Cut,
}

/// Elements whose content is not markup.
const RAW_TEXT: &[&str] = &[
    "script", "style", "textarea", "title", "iframe", "noscript", "xmp",
];

/// Reads one piece and moves `rest` past it. Every call consumes input.
pub(super) fn next<'a>(rest: &mut &'a str) -> Option<Piece<'a>> {
    loop {
        let input = *rest;
        if input.is_empty() {
            return None;
        }
        let Some(after) = input.strip_prefix('<') else {
            let end = input.find('<').unwrap_or(input.len());
            *rest = &input[end..];
            return Some(Piece::Text(&input[..end]));
        };
        if let Some(comment) = after.strip_prefix("!--") {
            let Some(end) = comment.find("-->") else {
                *rest = "";
                return Some(Piece::Cut);
            };
            *rest = &comment[end + 3..];
        } else if after.starts_with(['!', '?', '/']) {
            let Some(end) = after.find('>') else {
                *rest = "";
                return Some(Piece::Cut);
            };
            *rest = &after[end + 1..];
            if let Some(tag) = after.strip_prefix('/')
                && tag.starts_with(|c: char| c.is_ascii_alphabetic())
            {
                return Some(Piece::End(name(tag).0));
            }
        } else if after.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Some(start(after, rest));
        } else {
            *rest = after;
            return Some(Piece::Text("<"));
        }
    }
}

/// Moves past the content and end tag of a raw text element. Returns whether
/// the end tag exists, or nothing for other elements.
pub(super) fn skip_raw_text(element: &str, rest: &mut &str) -> Option<bool> {
    if !RAW_TEXT.contains(&element) {
        return None;
    }
    let mut search = *rest;
    while let Some(at) = search.find("</") {
        let after = &search[at + 2..];
        if name(after).0 == element {
            *rest = skip_past(after, '>');
            return Some(true);
        }
        search = after;
    }
    *rest = "";
    Some(false)
}

fn skip_past(input: &str, end: char) -> &str {
    input.find(end).map_or("", |at| &input[at + 1..])
}

fn name(input: &str) -> (String, &str) {
    let end = input
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .unwrap_or(input.len());
    (input[..end].to_ascii_lowercase(), &input[end..])
}

/// A tag that the input cuts off keeps the attributes that are complete.
fn start<'a>(input: &'a str, rest: &mut &'a str) -> Piece<'a> {
    let (element, mut input) = name(input);
    let mut attributes = Vec::new();
    loop {
        input = input.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if input.is_empty() {
            break;
        }
        if let Some(after) = input.strip_prefix('>') {
            input = after;
            break;
        }
        // The first character belongs to the name, even `=`.
        let first = input.chars().next().map_or(0, char::len_utf8);
        let end = input[first..]
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>' | '='))
            .map_or(input.len(), |at| at + first);
        let key = input[..end].to_ascii_lowercase();
        input = input[end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let mut value = String::new();
        if let Some(after) = input.strip_prefix('=') {
            let after = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
            if let Some(quote) = after.chars().next().filter(|c| matches!(c, '"' | '\'')) {
                let Some(end) = after[1..].find(quote) else {
                    *rest = "";
                    return Piece::Cut;
                };
                value = decode(&after[1..end + 1]);
                input = &after[end + 2..];
            } else {
                let end = after
                    .find(|c: char| c.is_ascii_whitespace() || c == '>')
                    .unwrap_or(after.len());
                value = decode(&after[..end]);
                input = &after[end..];
            }
        }
        attributes.push((key, value));
    }
    *rest = input;
    Piece::Start {
        name: element,
        attributes,
    }
}
