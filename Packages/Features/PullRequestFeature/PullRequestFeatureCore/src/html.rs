//! Parses GitHub's `bodyHTML` into a typed tree for a native renderer.
//!
//! The input is untrusted. Only allowlisted elements and attributes reach the
//! tree. An unknown element keeps its content and is named in
//! [`Document::unsupported`], so a view can show the raw Markdown instead.

mod blocks;
mod dom;
mod entities;
mod inline;
mod tokenizer;

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;

/// Bodies longer than this are not parsed.
pub const MAX_BYTES: usize = 1024 * 1024;
/// Elements nested deeper than this add their content to the last kept level.
pub const MAX_DEPTH: usize = 64;

#[derive(Debug, PartialEq)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// Math or a diagram, which only GitHub draws. The tree holds its source.
    pub needs_github: bool,
    /// Element names that the tree does not represent, and other losses.
    pub unsupported: BTreeSet<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TooLarge;

/// Returns the tree of `html`. Malformed markup gives a best-effort tree.
///
/// GitHub writes a task checkbox as the first inline of the first paragraph of
/// a list item. A view can count them in document order to toggle tasks.
pub fn parse(html: &str) -> Result<Document, TooLarge> {
    if html.len() > MAX_BYTES {
        return Err(TooLarge);
    }
    let mut unsupported = BTreeSet::new();
    let (nodes, needs_github) = dom::build(html, &mut unsupported);
    let blocks = blocks::blocks(&nodes, None, &mut unsupported);
    Ok(Document {
        blocks,
        needs_github,
        unsupported,
    })
}

/// The first line of text in `html`, without marks, for a row that shows one line.
pub fn first_line(html: &str) -> Option<String> {
    parse(html).ok()?.blocks.iter().find_map(block_line)
}

fn block_line(block: &Block) -> Option<String> {
    match block {
        Block::Paragraph { content, .. }
        | Block::Heading { content, .. }
        | Block::Code { content, .. } => inline_line(content),
        Block::Quote(blocks) => blocks.iter().find_map(block_line),
        Block::Alert { title, content, .. } => {
            inline_line(title).or_else(|| content.iter().find_map(block_line))
        }
        Block::List { items, .. } => items.iter().flatten().find_map(block_line),
        Block::Snippet(lines) => lines.iter().find_map(|line| inline_line(&line.content)),
        Block::Table(rows) => rows
            .iter()
            .flatten()
            .flat_map(|cell| &cell.content)
            .find_map(block_line),
        Block::Details {
            summary, content, ..
        } => inline_line(summary).or_else(|| content.iter().find_map(block_line)),
        Block::Rule | Block::Anchor(_) => None,
    }
}

fn inline_line(content: &[Inline]) -> Option<String> {
    fn push(content: &[Inline], out: &mut String) {
        for inline in content {
            match inline {
                Inline::Text(text) => out.push_str(text),
                Inline::Styled { content, .. } | Inline::Link { content, .. } => push(content, out),
                Inline::Image { alt, .. } => out.push_str(alt),
                Inline::Break => out.push('\n'),
                Inline::Media { .. } | Inline::Checkbox { .. } | Inline::Anchor(_) => {}
            }
        }
    }
    let mut text = String::new();
    push(content, &mut text);
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Paragraph {
        align: Option<Align>,
        content: Vec<Inline>,
    },
    Heading {
        level: u8,
        align: Option<Align>,
        content: Vec<Inline>,
    },
    Quote(Vec<Block>),
    Alert {
        kind: AlertKind,
        title: Vec<Inline>,
        content: Vec<Block>,
    },
    /// `start` is the first number of an ordered list.
    List {
        start: Option<u64>,
        items: Vec<Vec<Block>>,
    },
    /// Preformatted text. Whitespace and line ends are significant.
    Code {
        language: Option<String>,
        content: Vec<Inline>,
    },
    /// A permalink excerpt or a suggested change.
    Snippet(Vec<CodeLine>),
    Table(Vec<Vec<Cell>>),
    Details {
        open: bool,
        summary: Vec<Inline>,
        content: Vec<Block>,
    },
    Rule,
    /// The target of a `#fragment` link that has no text to hold it.
    Anchor(String),
}

#[derive(Debug, PartialEq)]
pub struct Cell {
    pub header: bool,
    pub align: Option<Align>,
    pub columns: u16,
    pub content: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Context,
    Added,
    Removed,
}

#[derive(Debug, PartialEq)]
pub struct CodeLine {
    pub number: Option<u64>,
    pub change: Change,
    pub content: Vec<Inline>,
}

/// The syntax colours that the macOS page draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Comment,
    Keyword,
    String,
    Constant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Strong,
    Emphasis,
    Strike,
    Underline,
    Code,
    Keyboard,
    Subscript,
    Superscript,
    Syntax(Token),
}

#[derive(Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Styled {
        style: Style,
        content: Vec<Inline>,
    },
    /// `url` is `http`, `https`, `mailto` or a `#fragment` in the same body.
    Link {
        url: String,
        content: Vec<Inline>,
    },
    /// The page blocks remote images, so a view shows `alt`.
    /// `emoji` marks a custom emoji, which has the size of the text.
    Image {
        alt: String,
        url: Option<String>,
        emoji: bool,
        /// The size that the element states, in points.
        width: Option<u32>,
        height: Option<u32>,
    },
    /// Video or audio.
    Media {
        url: Option<String>,
    },
    /// A task list marker. See [`parse`].
    Checkbox {
        checked: bool,
    },
    /// The target of a `#fragment` link.
    Anchor(String),
    Break,
}
