use super::{
    Inline, Style, Token,
    dom::{Element, Node},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Space {
    Collapse,
    Keep,
}

/// Elements that only group inline content, or whose look the tree ignores.
const TRANSPARENT: &[&str] = &[
    "span",
    "font",
    "small",
    "big",
    "mark",
    "abbr",
    "cite",
    "time",
    "relative-time",
    "g-emoji",
    "picture",
    "themed-picture",
    "source",
    "track",
    "wbr",
    "math-renderer",
    "label",
];

pub(super) fn append(
    node: &Node,
    space: Space,
    out: &mut Vec<Inline>,
    unsupported: &mut BTreeSet<String>,
) {
    let element = match node {
        Node::Text(value) => return text(value, space, out),
        Node::Element(element) => element,
    };
    if let Some(id) = element.attribute("id")
        && id.starts_with("user-content-")
    {
        out.push(Inline::Anchor(id.into()));
    }
    let style = style(element);
    match element.name.as_str() {
        "br" => out.push(Inline::Break),
        "q" => {
            text("“", space, out);
            for child in &element.children {
                append(child, space, out, unsupported);
            }
            text("”", space, out);
        }
        "img" => out.push(Inline::Image {
            alt: element.attribute("alt").unwrap_or_default().into(),
            url: element.attribute("src").and_then(url),
            emoji: element.has_class("emoji"),
            width: side(element.attribute("width")),
            height: side(element.attribute("height")),
        }),
        "video" | "audio" => out.push(Inline::Media {
            url: element.attribute("src").and_then(url),
        }),
        "input" => {
            if element
                .attribute("type")
                .is_some_and(|kind| kind.eq_ignore_ascii_case("checkbox"))
            {
                out.push(Inline::Checkbox {
                    checked: element.attribute("checked").is_some(),
                });
            }
        }
        name => {
            if name != "a" && style.is_none() && !TRANSPARENT.contains(&name) {
                unsupported.insert(name.into());
            }
            let mut content = Vec::new();
            for child in &element.children {
                append(child, space, &mut content, unsupported);
            }
            let href = element.attribute("href").filter(|_| name == "a");
            let link = href.and_then(url);
            if link.is_none() && href.is_some_and(is_relative) {
                unsupported.insert("(relative link)".into());
            }
            if let Some(url) = link {
                out.push(Inline::Link { url, content });
            } else if let Some(style) = style {
                out.push(Inline::Styled { style, content });
            } else {
                out.append(&mut content);
            }
        }
    }
}

pub(super) fn style(element: &Element) -> Option<Style> {
    match element.name.as_str() {
        "strong" | "b" => Some(Style::Strong),
        "em" | "i" | "var" | "dfn" => Some(Style::Emphasis),
        "del" | "s" | "strike" => Some(Style::Strike),
        "ins" | "u" => Some(Style::Underline),
        "code" | "tt" | "samp" => Some(Style::Code),
        "kbd" => Some(Style::Keyboard),
        "sub" => Some(Style::Subscript),
        "sup" => Some(Style::Superscript),
        "span" => token(element).map(Style::Syntax),
        _ => None,
    }
}

fn token(element: &Element) -> Option<Token> {
    element.classes().find_map(|class| match class {
        "pl-c" => Some(Token::Comment),
        "pl-k" | "pl-smi" | "pl-ent" => Some(Token::Keyword),
        "pl-s" | "pl-pds" | "pl-v" => Some(Token::String),
        "pl-en" | "pl-c1" | "pl-bu" => Some(Token::Constant),
        _ => None,
    })
}

fn text(value: &str, space: Space, out: &mut Vec<Inline>) {
    let value = match space {
        Space::Keep => value.replace("\r\n", "\n"),
        Space::Collapse => {
            let mut result = String::with_capacity(value.len());
            for c in value.chars() {
                if !c.is_ascii_whitespace() {
                    result.push(c);
                } else if !result.ends_with(' ') {
                    result.push(' ');
                }
            }
            result
        }
    };
    if value.is_empty() {
    } else if let Some(Inline::Text(last)) = out.last_mut() {
        last.push_str(&value);
    } else {
        out.push(Inline::Text(value));
    }
}

/// Drops what a browser ignores in a URL.
fn clean(raw: &str) -> String {
    raw.trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// A plain number of points. Percentages and other units are not a size here.
fn side(value: Option<&str>) -> Option<u32> {
    value?
        .trim()
        .parse()
        .ok()
        .filter(|side| (1..=8192).contains(side))
}

/// Returns a link that is safe to open, or nothing.
pub(super) fn url(raw: &str) -> Option<String> {
    let value = clean(raw);
    if value.chars().any(char::is_control) {
        return None;
    }
    if value.starts_with('#') {
        return Some(value);
    }
    // A backslash counts as a slash in a web URL.
    if value.starts_with('/') && !value.contains('\\') {
        return Some(match value.strip_prefix("//") {
            Some(_) => format!("https:{value}"),
            None => format!("https://github.com{value}"),
        });
    }
    let (scheme, rest) = value.split_once(':')?;
    let web = ["https", "http"]
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed));
    (web && rest.starts_with("//") || scheme.eq_ignore_ascii_case("mailto")).then_some(value)
}

/// Whether a refused link points into the page that shows it. A refused scheme
/// is unsafe, and dropping it loses nothing that the macOS page opens.
fn is_relative(raw: &str) -> bool {
    let value = clean(raw);
    let start = value.split(['/', '?', '#']).next().unwrap_or_default();
    !value.is_empty()
        && start.split_once(':').is_none_or(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")
        })
}

/// Removes the spaces that a browser does not draw. `after_space` carries over
/// element ends.
pub(super) fn tidy(content: &mut Vec<Inline>) {
    collapse(content, &mut true);
    trim_end(content);
}

fn collapse(content: &mut Vec<Inline>, after_space: &mut bool) {
    let mut index = 0;
    while index < content.len() {
        if matches!(content[index], Inline::Break) {
            trim_end(&mut content[..index]);
            *after_space = true;
        }
        match &mut content[index] {
            Inline::Text(value) => {
                if *after_space && value.starts_with(' ') {
                    value.remove(0);
                }
                if !value.is_empty() {
                    *after_space = value.ends_with(' ');
                }
            }
            Inline::Styled { content, .. } | Inline::Link { content, .. } => {
                collapse(content, after_space)
            }
            Inline::Image { .. } | Inline::Media { .. } | Inline::Checkbox { .. } => {
                *after_space = false
            }
            Inline::Anchor(_) | Inline::Break => {}
        }
        index += 1;
    }
    content.retain(|item| !is_empty(item));
}

fn trim_end(content: &mut [Inline]) -> bool {
    for item in content.iter_mut().rev() {
        match item {
            Inline::Text(value) => {
                value.truncate(value.trim_end_matches(' ').len());
                if !value.is_empty() {
                    return true;
                }
            }
            Inline::Styled { content, .. } | Inline::Link { content, .. } => {
                if trim_end(content) {
                    return true;
                }
            }
            Inline::Anchor(_) => {}
            _ => return true,
        }
    }
    false
}

fn is_empty(item: &Inline) -> bool {
    match item {
        Inline::Text(value) => value.is_empty(),
        Inline::Styled { content, .. } | Inline::Link { content, .. } => content.is_empty(),
        _ => false,
    }
}
