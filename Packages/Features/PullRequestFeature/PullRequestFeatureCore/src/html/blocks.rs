use super::{
    AlertKind, Align, Block, Cell, Change, CodeLine, Inline,
    dom::{Element, Node},
    inline::{self, Space},
};
use std::collections::BTreeSet;

type Unsupported = BTreeSet<String>;

/// Elements that end the current paragraph.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "blockquote",
    "body",
    "caption",
    "center",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "html",
    "li",
    "markdown-accessiblity-table",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];

pub(super) fn blocks(
    nodes: &[Node],
    align: Option<Align>,
    unsupported: &mut Unsupported,
) -> Vec<Block> {
    let mut out = Vec::new();
    let mut run = Vec::new();
    walk(nodes, align, &mut out, &mut run, unsupported);
    flush(align, &mut out, &mut run);
    settle_anchors(out)
}

/// A paragraph that holds only link targets would draw as a blank line. Its
/// targets move to the heading before it, or else to the text after it.
fn settle_anchors(blocks: Vec<Block>) -> Vec<Block> {
    fn only_anchors(content: &[Inline]) -> bool {
        content.iter().all(|item| match item {
            Inline::Anchor(_) => true,
            Inline::Styled { content, .. } | Inline::Link { content, .. } => only_anchors(content),
            _ => false,
        })
    }
    fn collect(content: Vec<Inline>, out: &mut Vec<String>) {
        for item in content {
            match item {
                Inline::Anchor(id) => out.push(id),
                Inline::Styled { content, .. } | Inline::Link { content, .. } => {
                    collect(content, out);
                }
                _ => {}
            }
        }
    }
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut waiting = Vec::new();
    for mut block in blocks {
        match block {
            Block::Paragraph { content, .. } if only_anchors(&content) => {
                let mut found = Vec::new();
                collect(content, &mut found);
                match out.last_mut() {
                    Some(Block::Heading { content, .. }) => {
                        content.extend(found.into_iter().map(Inline::Anchor));
                    }
                    _ => waiting.append(&mut found),
                }
                continue;
            }
            Block::Anchor(id) => {
                waiting.push(id);
                continue;
            }
            Block::Paragraph {
                ref mut content, ..
            }
            | Block::Heading {
                ref mut content, ..
            } => {
                content.splice(0..0, waiting.drain(..).map(Inline::Anchor));
            }
            _ => out.extend(waiting.drain(..).map(Block::Anchor)),
        }
        out.push(block);
    }
    out.extend(waiting.into_iter().map(Block::Anchor));
    out
}

fn walk(
    nodes: &[Node],
    align: Option<Align>,
    out: &mut Vec<Block>,
    run: &mut Vec<Inline>,
    unsupported: &mut Unsupported,
) {
    for node in nodes {
        match node {
            Node::Element(element) if BLOCKS.contains(&element.name.as_str()) => {
                flush(align, out, run);
                block(element, alignment(element).or(align), out, unsupported);
            }
            // A link or a style around blocks cannot stay around them.
            Node::Element(element) if holds_block(element) => {
                let linked = element.name == "a" && element.attribute("href").is_some();
                if linked || inline::style(element).is_some() {
                    unsupported.insert(format!("{} around blocks", element.name));
                }
                flush(align, out, run);
                walk(&element.children, align, out, run, unsupported);
                flush(align, out, run);
            }
            _ => inline::append(node, Space::Collapse, run, unsupported),
        }
    }
}

fn holds_block(element: &Element) -> bool {
    element.children.iter().any(|child| match child {
        Node::Element(child) => BLOCKS.contains(&child.name.as_str()) || holds_block(child),
        Node::Text(_) => false,
    })
}

fn flush(align: Option<Align>, out: &mut Vec<Block>, run: &mut Vec<Inline>) {
    let mut content = std::mem::take(run);
    inline::tidy(&mut content);
    if !content.is_empty() {
        out.push(Block::Paragraph { align, content });
    }
}

fn block(
    element: &Element,
    align: Option<Align>,
    out: &mut Vec<Block>,
    unsupported: &mut Unsupported,
) {
    let children = &element.children;
    match element.name.as_str() {
        name @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => out.push(Block::Heading {
            level: name.as_bytes()[1] - b'0',
            align,
            content: line(children, unsupported),
        }),
        "blockquote" => out.push(Block::Quote(blocks(children, align, unsupported))),
        "ul" | "ol" => list(element, align, out, unsupported),
        "pre" => out.push(code(element, None, unsupported)),
        "table" => table(element, out, unsupported),
        "details" => details(element, align, out, unsupported),
        "hr" => out.push(Block::Rule),
        "div" => div(element, align, out, unsupported),
        name @ ("dl" | "dt" | "dd") => {
            unsupported.insert(name.into());
            out.append(&mut blocks(children, align, unsupported));
        }
        // Other groups add their content in place.
        _ => out.append(&mut blocks(children, align, unsupported)),
    }
}

/// Inline content of an element that may hold blocks, such as a `summary`.
fn line(nodes: &[Node], unsupported: &mut Unsupported) -> Vec<Inline> {
    fn add(nodes: &[Node], out: &mut Vec<Inline>, unsupported: &mut Unsupported) {
        for node in nodes {
            match node {
                Node::Element(element) if BLOCKS.contains(&element.name.as_str()) => {
                    if !matches!(
                        element.name.as_str(),
                        "p" | "div" | "h1" | "h2" | "h3" | "h4"
                    ) {
                        unsupported.insert(format!("{} in a line", element.name));
                    }
                    if !out.is_empty() {
                        out.push(Inline::Text(" ".into()));
                    }
                    add(&element.children, out, unsupported);
                }
                _ => inline::append(node, Space::Collapse, out, unsupported),
            }
        }
    }
    let mut out = Vec::new();
    add(nodes, &mut out, unsupported);
    inline::tidy(&mut out);
    out
}

fn list(
    element: &Element,
    align: Option<Align>,
    out: &mut Vec<Block>,
    unsupported: &mut Unsupported,
) {
    let start = (element.name == "ol").then(|| {
        element
            .attribute("start")
            .and_then(|value| value.parse().ok())
            .unwrap_or(1)
    });
    let mut items = Vec::new();
    for child in &element.children {
        let item = match child {
            Node::Element(item) if item.name == "li" => {
                let mut content = blocks(&item.children, align, unsupported);
                if let Some(id) = item.attribute("id")
                    && id.starts_with("user-content-")
                {
                    // A footnote link ends at a list item.
                    content.insert(0, Block::Anchor(id.into()));
                    content = settle_anchors(content);
                }
                content
            }
            _ => blocks(std::slice::from_ref(child), align, unsupported),
        };
        if !item.is_empty() {
            items.push(item);
        }
    }
    out.push(Block::List { start, items });
}

fn code(element: &Element, language: Option<String>, unsupported: &mut Unsupported) -> Block {
    let mut content = Vec::new();
    let mut append = |nodes: &[Node]| {
        for node in nodes {
            inline::append(node, Space::Keep, &mut content, unsupported);
        }
    };
    // `<pre><code>` is one code block, not inline code in a block.
    match element.children.as_slice() {
        [Node::Element(code)] if code.name == "code" => append(&code.children),
        nodes => append(nodes),
    }
    // HTML ignores the line end after `<pre>`.
    if let Some(Inline::Text(first)) = content.first_mut()
        && first.starts_with('\n')
    {
        first.remove(0);
    }
    Block::Code {
        language: language.or_else(|| element.attribute("lang").map(str::to_owned)),
        content,
    }
}

fn div(
    element: &Element,
    align: Option<Align>,
    out: &mut Vec<Block>,
    unsupported: &mut Unsupported,
) {
    let language = element.classes().find_map(|class| {
        class
            .strip_prefix("highlight-source-")
            .or_else(|| class.strip_prefix("highlight-text-"))
    });
    if let Some(language) = language
        && let [Node::Element(pre)] = element.children.as_slice()
        && pre.name == "pre"
    {
        out.push(code(pre, Some(language.into()), unsupported));
        return;
    }
    let kind = element.classes().find_map(|class| match class {
        "markdown-alert-note" => Some(AlertKind::Note),
        "markdown-alert-tip" => Some(AlertKind::Tip),
        "markdown-alert-important" => Some(AlertKind::Important),
        "markdown-alert-warning" => Some(AlertKind::Warning),
        "markdown-alert-caution" => Some(AlertKind::Caution),
        _ => None,
    });
    let Some(kind) = kind else {
        out.append(&mut blocks(&element.children, align, unsupported));
        return;
    };
    let mut title = Vec::new();
    let mut content = Vec::new();
    let mut run = Vec::new();
    for child in &element.children {
        match child {
            Node::Element(p) if p.has_class("markdown-alert-title") => {
                title = line(&p.children, unsupported);
            }
            _ => walk(
                std::slice::from_ref(child),
                align,
                &mut content,
                &mut run,
                unsupported,
            ),
        }
    }
    flush(align, &mut content, &mut run);
    let content = settle_anchors(content);
    out.push(Block::Alert {
        kind,
        title,
        content,
    });
}

fn details(
    element: &Element,
    align: Option<Align>,
    out: &mut Vec<Block>,
    unsupported: &mut Unsupported,
) {
    let mut summary = None;
    let mut content = Vec::new();
    let mut run = Vec::new();
    for child in &element.children {
        match child {
            Node::Element(first) if first.name == "summary" && summary.is_none() => {
                summary = Some(line(&first.children, unsupported));
            }
            _ => walk(
                std::slice::from_ref(child),
                align,
                &mut content,
                &mut run,
                unsupported,
            ),
        }
    }
    flush(align, &mut content, &mut run);
    let content = settle_anchors(content);
    out.push(Block::Details {
        open: element.attribute("open").is_some(),
        summary: summary.unwrap_or_default(),
        content,
    });
}

/// Collects the rows. Content outside a cell goes to `stray`, so it stays visible.
fn rows<'a>(element: &'a Element, rows_out: &mut Vec<&'a Element>, stray: &mut Vec<&'a Node>) {
    for child in &element.children {
        match child {
            Node::Element(row) if row.name == "tr" => rows_out.push(row),
            Node::Element(group)
                if matches!(
                    group.name.as_str(),
                    "thead" | "tbody" | "tfoot" | "colgroup"
                ) =>
            {
                rows(group, rows_out, stray);
            }
            Node::Text(text) if text.trim().is_empty() => {}
            other => stray.push(other),
        }
    }
}

fn table(element: &Element, out: &mut Vec<Block>, unsupported: &mut Unsupported) {
    let mut found = Vec::new();
    let mut stray = Vec::new();
    rows(element, &mut found, &mut stray);
    // A caption or loose text goes above the table.
    for node in stray {
        out.append(&mut blocks(std::slice::from_ref(node), None, unsupported));
    }
    let is_code =
        |cell: &Node| matches!(cell, Node::Element(cell) if cell.has_class("blob-code-inner"));
    if found.iter().any(|row| row.children.iter().any(is_code)) {
        let lines = found
            .iter()
            .map(|row| code_line(row, unsupported))
            .collect();
        out.push(Block::Snippet(lines));
        return;
    }
    let mut table = Vec::new();
    for row in found {
        let mut cells = Vec::new();
        for child in &row.children {
            match child {
                Node::Element(cell) if matches!(cell.name.as_str(), "td" | "th") => {
                    if cell.attribute("rowspan").is_some_and(|rows| rows != "1") {
                        unsupported.insert("rowspan".into());
                    }
                    cells.push(Cell {
                        header: cell.name == "th",
                        align: alignment(cell),
                        columns: cell
                            .attribute("colspan")
                            .and_then(|value| value.parse().ok())
                            .map_or(1, |columns: u16| columns.clamp(1, 1000)),
                        content: blocks(&cell.children, alignment(cell), unsupported),
                    });
                }
                Node::Text(text) if text.trim().is_empty() => {}
                other => out.append(&mut blocks(std::slice::from_ref(other), None, unsupported)),
            }
        }
        table.push(cells);
    }
    out.push(Block::Table(table));
}

fn code_line(row: &Element, unsupported: &mut Unsupported) -> CodeLine {
    let mut line = CodeLine {
        number: None,
        change: Change::Context,
        content: Vec::new(),
    };
    for child in &row.children {
        let cell = match child {
            Node::Element(cell) => cell,
            Node::Text(text) if text.trim().is_empty() => continue,
            Node::Text(_) => {
                inline::append(child, Space::Keep, &mut line.content, unsupported);
                continue;
            }
        };
        // A suggestion has no old or new number, only a placeholder.
        line.number = line.number.or_else(|| {
            cell.attribute("data-line-number")
                .and_then(|value| value.parse().ok())
        });
        if cell.has_class("blob-code-addition") {
            line.change = Change::Added;
        } else if cell.has_class("blob-code-deletion") {
            line.change = Change::Removed;
        }
        for node in &cell.children {
            inline::append(node, Space::Keep, &mut line.content, unsupported);
        }
    }
    line
}

fn alignment(element: &Element) -> Option<Align> {
    if element.name == "center" {
        return Some(Align::Center);
    }
    match element.attribute("align")?.to_ascii_lowercase().as_str() {
        "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        _ => None,
    }
}
