use super::{MAX_DEPTH, entities::decode, tokenizer};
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
    let mut removed: Option<(String, usize)> = None;
    let mut rest = html;
    while let Some(piece) = tokenizer::next(&mut rest) {
        match piece {
            tokenizer::Piece::Text(text) => {
                if removed.is_none() {
                    push(&mut open, Node::Text(decode(text)));
                }
            }
            tokenizer::Piece::Start { name, attributes } => {
                if tokenizer::skip_raw_text(&name, &mut rest) {
                    continue;
                }
                let void = VOID.contains(&name.as_str());
                let element = element(name, attributes);
                needs_github |= element.name == "math-renderer"
                    || element.has_class("js-render-needs-enrichment");
                // The spinner that the GitHub page shows while it draws a diagram.
                let loader = element.has_class("js-render-enrichment-loader");
                let name = element.name.clone();
                if let Some((inside, depth)) = &mut removed {
                    *depth += usize::from(*inside == name);
                } else if loader || REMOVED.contains(&name.as_str()) {
                    if !void {
                        removed = Some((name, 1));
                    }
                } else if void {
                    push(&mut open, Node::Element(element));
                } else if open.len() > MAX_DEPTH {
                    flattened += 1;
                    unsupported.insert("(too deep)".into());
                } else {
                    open.push(element);
                }
            }
            tokenizer::Piece::End(name) => {
                if let Some((inside, depth)) = &mut removed {
                    *depth -= usize::from(*inside == name);
                    if *depth == 0 {
                        removed = None;
                    }
                } else if flattened > 0 {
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

fn push(open: &mut [Element], node: Node) {
    if let Some(parent) = open.last_mut() {
        parent.children.push(node);
    }
}

fn close(open: &mut Vec<Element>) {
    if let Some(element) = open.pop() {
        push(open, Node::Element(element));
    }
}
