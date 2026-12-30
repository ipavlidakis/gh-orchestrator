//! Turns one `bodyHTML` into the blocks to draw and the texts to select, once.

use pull_request_feature_core::html::{
    self, AlertKind, Align, Block, Change, Inline, Style, Token,
};
use std::collections::HashMap;
use std::ops::Range;

/// One comment or description.
#[derive(Clone, Default, PartialEq)]
pub struct Source {
    /// The id that GitHub gives the comment. It stays across refreshes.
    pub id: String,
    pub author: String,
    /// Stands after the author, in the secondary colour.
    pub note: String,
    pub bot: bool,
    pub avatar: Option<String>, // The address of the picture of the author.
    pub html: String,
    /// Shown when the parser cannot keep all of `html`.
    pub markdown: String,
    /// A line of the timeline, which has no card. `markdown` is its text.
    pub event: Option<Event>,
    /// The header of the Conversation. The other fields are unused.
    pub head: Option<super::head::Head>,
}

#[derive(Clone, PartialEq)]
pub struct Event {
    pub symbol: &'static str,
    /// The parts of `markdown` that are links, and where they lead.
    pub links: Vec<(Range<usize>, String)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Face {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub code: bool,
    pub placeholder: bool,
    pub token: Option<Token>,
    pub change: Option<Change>,
    pub muted: bool, // In the secondary colour.
    /// In the foreground colour, on a line that is secondary.
    pub strong: bool,
    pub quiet: bool, // A link that looks as the text around it.
}

impl Face {
    pub const PLAIN: Self = Self {
        bold: false,
        italic: false,
        strike: false,
        underline: false,
        code: false,
        placeholder: false,
        token: None,
        change: None,
        muted: false,
        strong: false,
        quiet: false,
    };
}

/// A run of text that wraps as one paragraph.
#[derive(Debug, Default)]
pub(super) struct Text {
    pub text: String,
    pub faces: Vec<(Range<usize>, Face)>,
    pub links: Vec<(Range<usize>, String)>,
    /// What a copy puts between the text before and this one.
    pub before: &'static str,
    /// The `details` elements around it, outermost first.
    pub within: Vec<usize>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Kind {
    Paragraph,
    Heading(u8),
}

#[derive(Debug)]
pub(super) struct Item {
    pub marker: String,
    pub task: Option<bool>,
    pub content: Vec<Node>,
}

#[derive(Debug)]
pub(super) struct Cell {
    pub header: bool,
    pub align: Option<Align>,
    pub content: Vec<Node>,
}

#[derive(Debug)]
pub(super) enum Node {
    Text(usize, Kind, Option<Align>),
    Code(usize),
    Snippet(usize, Vec<Option<u64>>),
    Quote(Vec<Node>),
    Alert(AlertKind, Vec<Node>),
    List(Vec<Item>),
    Table {
        rows: Vec<Vec<Cell>>,
    },
    Details {
        id: usize,
        open: bool,
        summary: usize,
        content: Vec<Node>,
    },
    Rule,
}

#[derive(Debug, Default)]
pub(super) struct Body {
    pub nodes: Vec<Node>,
    /// In reading order.
    pub texts: Vec<Text>,
    /// A `#fragment` target and the first text at or after it.
    pub anchors: Vec<(String, usize)>,
    pub needs_github: bool,
    /// The `details` that each summary text opens.
    pub summaries: HashMap<usize, usize>,
    /// The first text of each top-level block.
    pub starts: Vec<usize>,
    /// The symbol of a line of the timeline.
    pub event: Option<&'static str>,
    pub head: Option<Box<super::head::Parts>>,
}

impl Body {
    pub fn new(source: &Source) -> Self {
        if let Some(head) = &source.head {
            return super::head::body(head);
        }
        if let Some(event) = &source.event {
            let text = Text {
                text: source.markdown.clone(),
                links: event.links.clone(),
                before: "\n\n",
                ..Default::default()
            };
            return Self {
                nodes: vec![Node::Text(0, Kind::Paragraph, None)],
                texts: vec![text],
                starts: vec![0],
                event: Some(event.symbol),
                ..Default::default()
            };
        }
        let parsed = html::parse(&source.html)
            .ok()
            .filter(|document| document.unsupported.is_empty());
        let mut builder = Builder {
            join: "\n\n",
            ..Default::default()
        };
        let Some(document) = parsed else {
            let text = Text {
                text: source.markdown.clone(),
                ..Default::default()
            };
            let index = builder.push(text);
            builder.body.nodes = vec![Node::Text(index, Kind::Paragraph, None)];
            builder.body.starts = vec![index];
            return builder.body;
        };
        builder.body.needs_github = document.needs_github;
        for block in &document.blocks {
            let start = builder.body.texts.len();
            let nodes = builder.blocks(std::slice::from_ref(block));
            builder.body.starts.extend(nodes.iter().map(|_| start));
            builder.body.nodes.extend(nodes);
        }
        builder.body
    }
}

#[derive(Default)]
struct Builder {
    body: Body,
    join: &'static str,
    /// Replaces `join` for the next text.
    next: Option<&'static str>,
    within: Vec<usize>,
    details: usize,
}

impl Builder {
    fn push(&mut self, mut text: Text) -> usize {
        text.before = self.next.take().unwrap_or(self.join);
        text.within = self.within.clone();
        self.body.texts.push(text);
        self.body.texts.len() - 1
    }

    fn line(&mut self, content: &[Inline], face: Face) -> usize {
        let mut text = Text::default();
        self.inline(content, face, &mut text);
        self.push(text)
    }

    fn inline(&mut self, content: &[Inline], face: Face, out: &mut Text) {
        for item in content {
            match item {
                Inline::Text(value) => add(out, value, face),
                Inline::Break => add(out, "\n", face),
                Inline::Styled { style, content } => {
                    let mut face = face;
                    // GPUI has no baseline shift, and "x2" would read as a
                    // name. A raised or lowered part gets a mark instead.
                    let mark = match style {
                        Style::Superscript => Some("^"),
                        Style::Subscript => Some("_"),
                        _ => None,
                    }
                    .filter(|_| !out.text.is_empty() && !out.text.ends_with(char::is_whitespace));
                    let grouped = mark.is_some() && !one_word(content);
                    if let Some(mark) = mark {
                        add(out, mark, face);
                    }
                    if grouped {
                        add(out, "(", face);
                    }
                    match style {
                        Style::Strong => face.bold = true,
                        Style::Emphasis => face.italic = true,
                        Style::Strike => face.strike = true,
                        Style::Underline => face.underline = true,
                        Style::Code | Style::Keyboard => face.code = true,
                        Style::Subscript | Style::Superscript => {}
                        Style::Syntax(token) => face.token = Some(*token),
                    }
                    self.inline(content, face, out);
                    if grouped {
                        add(out, ")", face);
                    }
                }
                Inline::Link { url, content } => {
                    let start = out.text.len();
                    self.inline(content, face, out);
                    if out.text.len() > start {
                        out.links.push((start..out.text.len(), url.clone()));
                    }
                }
                Inline::Image { alt, emoji, .. } => {
                    let face = Face {
                        placeholder: !emoji,
                        ..face
                    };
                    match (*emoji, alt.is_empty()) {
                        (true, _) => add(out, alt, face),
                        (false, true) => add(out, "[image]", face),
                        (false, false) => add(out, &format!("[image: {alt}]"), face),
                    }
                }
                Inline::Media { .. } => add(
                    out,
                    "[video or audio]",
                    Face {
                        placeholder: true,
                        ..face
                    },
                ),
                Inline::Checkbox { checked } => add(out, if *checked { "☑" } else { "☐" }, face),
                Inline::Anchor(id) => {
                    self.body.anchors.push((id.clone(), self.body.texts.len()));
                }
            }
        }
    }

    fn blocks(&mut self, blocks: &[Block]) -> Vec<Node> {
        blocks
            .iter()
            .filter_map(|block| self.block(block))
            .collect()
    }

    fn block(&mut self, block: &Block) -> Option<Node> {
        let plain = Face::default();
        let bold = Face {
            bold: true,
            ..plain
        };
        Some(match block {
            Block::Paragraph { align, content } => {
                Node::Text(self.line(content, plain), Kind::Paragraph, *align)
            }
            Block::Heading {
                level,
                align,
                content,
            } => Node::Text(self.line(content, bold), Kind::Heading(*level), *align),
            Block::Quote(content) => Node::Quote(self.blocks(content)),
            Block::Alert {
                kind,
                title,
                content,
            } => {
                let title = Node::Text(self.line(title, bold), Kind::Paragraph, None);
                let mut nodes = vec![title];
                nodes.extend(self.blocks(content));
                Node::Alert(*kind, nodes)
            }
            Block::List { start, items } => self.list(*start, items),
            Block::Code { content, .. } => {
                let mut text = Text::default();
                self.inline(
                    content,
                    Face {
                        code: true,
                        ..plain
                    },
                    &mut text,
                );
                // The line end before `</pre>` draws an empty line.
                if text.text.ends_with('\n') {
                    text.text.pop();
                    clip(&mut text);
                }
                Node::Code(self.push(text))
            }
            Block::Snippet(lines) => {
                let mut text = Text::default();
                for (index, line) in lines.iter().enumerate() {
                    let face = Face {
                        code: true,
                        change: Some(line.change),
                        ..plain
                    };
                    if index > 0 {
                        add(&mut text, "\n", face);
                    }
                    self.inline(&line.content, face, &mut text);
                }
                let numbers = lines.iter().map(|line| line.number).collect();
                Node::Snippet(self.push(text), numbers)
            }
            Block::Table(rows) => self.table(rows),
            Block::Details {
                open,
                summary,
                content,
            } => {
                let id = self.details;
                self.details += 1;
                let summary = self.line(summary, bold);
                self.body.summaries.insert(summary, id);
                self.within.push(id);
                let content = self.blocks(content);
                self.within.pop();
                Node::Details {
                    id,
                    open: *open,
                    summary,
                    content,
                }
            }
            Block::Rule => Node::Rule,
            Block::Anchor(id) => {
                self.body.anchors.push((id.clone(), self.body.texts.len()));
                return None;
            }
        })
    }

    fn list(&mut self, start: Option<u64>, items: &[Vec<Block>]) -> Node {
        let join = std::mem::replace(&mut self.join, "\n");
        let mut out = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            self.next = (index == 0).then_some(self.next.unwrap_or(join));
            let mut blocks = item.as_slice();
            // GitHub writes the task marker first in the first paragraph.
            let mut first = None;
            let mut task = None;
            if let Some(Block::Paragraph { align, content }) = blocks.first()
                && let Some(Inline::Checkbox { checked }) = content.first()
            {
                task = Some(*checked);
                let mut text = Text::default();
                self.inline(&content[1..], Face::default(), &mut text);
                trim_start(&mut text);
                first = Some(Node::Text(self.push(text), Kind::Paragraph, *align));
                blocks = &blocks[1..];
            }
            let mut content: Vec<Node> = first.into_iter().collect();
            content.extend(self.blocks(blocks));
            let marker = match start {
                Some(start) => format!("{}.", start.saturating_add(index as u64)),
                None => "•".into(),
            };
            out.push(Item {
                marker,
                task,
                content,
            });
        }
        self.join = join;
        Node::List(out)
    }

    fn table(&mut self, rows: &[Vec<html::Cell>]) -> Node {
        let join = std::mem::replace(&mut self.join, " ");
        let mut out = Vec::with_capacity(rows.len());
        for (row_index, row) in rows.iter().enumerate() {
            let mut cells = Vec::with_capacity(row.len());
            for (column, cell) in row.iter().enumerate() {
                self.next = Some(match (row_index, column) {
                    (0, 0) => join,
                    (_, 0) => "\n",
                    _ => "\t",
                });
                let from = self.body.texts.len();
                let mut content = self.blocks(&cell.content);
                if from == self.body.texts.len() {
                    // An empty cell keeps its column in a copy.
                    let index = self.push(Text::default());
                    content.push(Node::Text(index, Kind::Paragraph, None));
                }
                if cell.header {
                    for text in &mut self.body.texts[from..] {
                        let all = 0..text.text.len();
                        text.faces.iter_mut().for_each(|(_, face)| face.bold = true);
                        if text.faces.is_empty() && !all.is_empty() {
                            text.faces.push((
                                all,
                                Face {
                                    bold: true,
                                    ..Face::default()
                                },
                            ));
                        }
                    }
                }
                cells.push(Cell {
                    header: cell.header,
                    align: cell.align,
                    content,
                });
            }
            out.push(cells);
        }
        self.join = join;
        Node::Table { rows: out }
    }
}

/// Whether content is letters and digits only, so a mark before it is clear.
fn one_word(content: &[Inline]) -> bool {
    content.iter().all(|item| match item {
        Inline::Text(value) => value.chars().all(char::is_alphanumeric),
        Inline::Styled { content, .. } | Inline::Link { content, .. } => one_word(content),
        Inline::Anchor(_) => true,
        _ => false,
    })
}

fn add(out: &mut Text, value: &str, face: Face) {
    if value.is_empty() {
        return;
    }
    let start = out.text.len();
    out.text.push_str(value);
    match out.faces.last_mut() {
        Some((range, last)) if *last == face && range.end == start => range.end = out.text.len(),
        _ => out.faces.push((start..out.text.len(), face)),
    }
}

/// Keeps the ranges inside a text that lost bytes at its end.
fn clip(text: &mut Text) {
    let length = text.text.len();
    for (range, _) in &mut text.faces {
        range.end = range.end.min(length);
    }
    text.faces.retain(|(range, _)| !range.is_empty());
    for (range, _) in &mut text.links {
        range.end = range.end.min(length);
    }
    text.links.retain(|(range, _)| !range.is_empty());
}

fn trim_start(text: &mut Text) {
    let cut = text.text.len() - text.text.trim_start_matches(' ').len();
    text.text.drain(..cut);
    let shift = |range: &mut Range<usize>| {
        range.start = range.start.saturating_sub(cut);
        range.end = range.end.saturating_sub(cut);
    };
    text.faces.iter_mut().for_each(|(range, _)| shift(range));
    text.links.iter_mut().for_each(|(range, _)| shift(range));
    text.faces.retain(|(range, _)| !range.is_empty());
    text.links.retain(|(range, _)| !range.is_empty());
}
