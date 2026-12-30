use super::{
    MAX_DEPTH,
    entities::{decode, has_unknown},
    tokenizer,
};
use std::collections::BTreeSet;

pub(super) enum Node {
    Text(String),
    Element(Element),
}

pub(super) struct Element {
    pub name: String,
    attributes: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attribute("class")
            .unwrap_or_default()
            .split_ascii_whitespace()
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.classes().any(|name| name == class)
    }
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];

/// Elements that are removed with their content, like the macOS page does.
const REMOVED: &[&str] = &[
    "script", "style", "template", "svg", "math", "iframe", "object", "embed", "noscript", "form",
    "button", "textarea", "select", "title", "xmp",
];

/// ponytail: no implied end tags (`<li>a<li>b` nests). GitHub serialises every
/// end tag. Use html5ever if bodies from another source must parse.
/// Returns the nodes, and whether GitHub must draw some of them.
pub(super) fn build(html: &str, unsupported: &mut BTreeSet<String>) -> (Vec<Node>, bool) {
    let mut needs_github = false;
    let mut open = vec![element(String::new(), Vec::new())];
    // Open elements past the depth limit. Their end tags close nothing else.
    let mut flattened = 0_usize;
    let mut removed = Removed::default();
    let mut rest = html;
    while let Some(piece) = tokenizer::next(&mut rest) {
        match piece {
            tokenizer::Piece::Text(text) => {
                if removed.open.is_empty() {
                    if has_unknown(text) {
                        unsupported.insert("(unknown entity)".into());
                    }
                    push(&mut open, Node::Text(decode(text)));
                }
            }
            tokenizer::Piece::Cut => {
                unsupported.insert("(cut off)".into());
            }
            tokenizer::Piece::Start { name, attributes } => {
                if let Some(closed) = tokenizer::skip_raw_text(&name, &mut rest) {
                    if !closed {
                        unsupported.insert(format!("(unclosed {name})"));
                    }
                    continue;
                }
                let void = VOID.contains(&name.as_str());
                if !removed.open.is_empty() {
                    if !void {
                        removed.push(name);
                    }
                    continue;
                }
                let element = element(name, attributes);
                needs_github |= element.name == "math-renderer"
                    || element.has_class("js-render-needs-enrichment");
                // Text for screen readers, and the spinner that the GitHub page
                // shows while it draws a diagram.
                let hidden = element.has_class("sr-only")
                    || element.has_class("js-render-enrichment-loader");
                if hidden || REMOVED.contains(&element.name.as_str()) {
                    if !void {
                        removed.push(element.name);
                    }
                    continue;
                }
                if element.name == "li" && inside_item(&open) {
                    unsupported.insert("li in li".into());
                }
                if void {
                    push(&mut open, Node::Element(element));
                } else if open.len() > MAX_DEPTH {
                    flattened += 1;
                    unsupported.insert("(too deep)".into());
                } else {
                    open.push(element);
                }
            }
            tokenizer::Piece::End(name) => {
                if !removed.open.is_empty() {
                    if removed.close(&name) || !open.iter().skip(1).any(|e| e.name == name) {
                        continue;
                    }
                    // An element around the removed one ends, so it never will.
                    unsupported.insert(format!("(unclosed {})", removed.open[0]));
                    removed = Removed::default();
                }
                if flattened > 0 {
                    flattened -= 1;
                } else if let Some(at) = open.iter().rposition(|e| e.name == name)
                    && at > 0
                {
                    while open.len() > at {
                        close(&mut open);
                    }
                }
            }
        }
    }
    if let Some(name) = removed.open.first() {
        unsupported.insert(format!("(unclosed {name})"));
    }
    while open.len() > 1 {
        close(&mut open);
    }
    let nodes = open.pop().map_or_else(Vec::new, |root| root.children);
    (nodes, needs_github)
}

fn element(name: String, attributes: Vec<(String, String)>) -> Element {
    Element {
        name,
        attributes,
        children: Vec::new(),
    }
}

/// Adjacent text stays one node, so hostile input cannot make millions.
fn push(open: &mut [Element], node: Node) {
    let Some(parent) = open.last_mut() else {
        return;
    };
    match (parent.children.last_mut(), node) {
        (Some(Node::Text(last)), Node::Text(text)) => last.push_str(&text),
        (_, node) => parent.children.push(node),
    }
}

fn close(open: &mut Vec<Element>) {
    if let Some(element) = open.pop() {
        push(open, Node::Element(element));
    }
}

/// The open elements from the removed one inwards. Their end tags do not end an
/// element around it.
#[derive(Default)]
struct Removed {
    open: Vec<String>,
    past_limit: usize,
}

impl Removed {
    fn push(&mut self, name: String) {
        if self.open.len() < MAX_DEPTH {
            self.open.push(name);
        } else {
            self.past_limit += 1;
        }
    }

    /// Returns whether the end tag belongs to the removed content.
    fn close(&mut self, name: &str) -> bool {
        if self.past_limit > 0 {
            self.past_limit -= 1;
        } else if let Some(at) = self.open.iter().rposition(|open| open == name) {
            self.open.truncate(at);
        } else {
            return false;
        }
        true
    }
}

/// Whether the nearest list or list item around is an item.
fn inside_item(open: &[Element]) -> bool {
    open.iter()
        .rev()
        .find(|e| matches!(e.name.as_str(), "li" | "ul" | "ol"))
        .is_some_and(|e| e.name == "li")
}
