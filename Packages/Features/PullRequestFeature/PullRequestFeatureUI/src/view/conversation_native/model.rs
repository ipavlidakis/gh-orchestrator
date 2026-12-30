//! Turns one `bodyHTML` into the blocks to draw and the texts to select, once.

use pull_request_feature_core::html::{
    self, AlertKind, Align, Block, Change, Inline, Style, Token,
};
use pull_request_feature_core::review::tasks;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

mod images;
use images::linked;
pub(super) use images::{Picture, Piece};
pub(super) mod row;
pub(super) use row::Shows;
pub use row::{Row, RowKind, Verdict};
mod table;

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
    /// A row of the timeline. `note` is its time, and `markdown` the message
    /// of a commit. The description has none.
    pub row: Option<Row>,
    /// The viewer may change the task boxes of the body.
    pub tasks: bool,
    /// A task that GitHub has yet to confirm: its number and its new state.
    pub pending: Option<(usize, bool)>,
    /// The header of the Conversation. The other fields are unused.
    pub head: Option<super::head::Head>,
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
    /// A paragraph with pictures: its texts and pictures, side by side.
    Flow(Vec<Piece>, Option<Align>),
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
    /// The first text of each task item: its number in the body, and its state.
    pub tasks: HashMap<usize, (usize, bool)>,
    /// The task boxes can be pressed.
    pub editable: bool,
    pub pending: Option<(usize, bool)>,
    /// The first text of each top-level block.
    pub starts: Vec<usize>,
    /// The pictures, by the empty text that stands for each.
    pub images: HashMap<usize, images::Picture>,
    pub row: Option<Box<row::Parts>>,
    pub shows: Shows,
    /// The addresses of the controls that this view made itself.
    pub actions: HashSet<String>,
    pub head: Option<Box<super::head::Parts>>,
}

impl Body {
    pub fn new(source: &Source) -> Self {
        if let Some(head) = &source.head {
            return super::head::body(head);
        }
        let mut builder = Builder {
            join: "\n\n",
            ..Default::default()
        };
        let parts = source.row.as_ref().map(|row| builder.header(source, row));
        if let Some(parts) = parts {
            if parts.row.line() {
                return row::line_body(builder, parts);
            }
            builder.within = match parts.row.kind {
                RowKind::Card | RowKind::Thread => vec![row::CARD],
                _ => Vec::new(),
            };
            builder.body.row = Some(Box::new(parts));
        }
        builder.content(source);
        // As the page does: the boxes can be changed only if they are the tasks
        // of the Markdown. A difference would change the text of another task.
        builder.body.editable = source.tasks && !builder.stray && {
            let found = tasks(&source.markdown);
            let tasks = &builder.body.tasks;
            found.len() == tasks.len()
                && tasks
                    .values()
                    .all(|&(at, checked)| found[at].checked == checked)
        };
        builder.body.pending = source.pending;
        if let Some(row) = source.row.as_ref().filter(|row| row.last && row.more) {
            let more = builder.more(row);
            builder.body.row.as_mut().expect("a row").more = Some(more);
        }
        builder.body
    }
}

impl Builder {
    fn content(&mut self, source: &Source) {
        // A comment that waits for its review has no HTML of GitHub yet.
        let html = !source.html.is_empty() || source.markdown.is_empty();
        let parsed = html::parse(&source.html)
            .ok()
            .filter(|document| html && document.unsupported.is_empty());
        let Some(document) = parsed else {
            // A review without text has no block.
            if source.markdown.is_empty() && source.row.is_some() {
                return;
            }
            let text = Text {
                text: source.markdown.clone(),
                ..Default::default()
            };
            let index = self.push(text);
            self.body.nodes = vec![Node::Text(index, Kind::Paragraph, None)];
            self.body.starts = vec![index];
            return;
        };
        self.body.needs_github = document.needs_github;
        for block in &document.blocks {
            let start = self.body.texts.len();
            let nodes = self.blocks(std::slice::from_ref(block));
            self.body.starts.extend(nodes.iter().map(|_| start));
            self.body.nodes.extend(nodes);
        }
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
    /// A box stands outside the start of a list item.
    stray: bool,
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
                    out.links.retain(|(range, _)| range.start < start);
                    if out.text.len() > start {
                        out.links.push((start..out.text.len(), url.clone()));
                    }
                }
                Inline::Image {
                    alt, emoji: true, ..
                } => add(out, alt, face),
                // A picture that stands in no paragraph, or of another host.
                Inline::Image { alt, url, .. } => {
                    let name = if alt.is_empty() { "image" } else { alt };
                    linked(out, name, url.as_ref(), face);
                }
                Inline::Media { url } => linked(out, "[video or audio]", url.as_ref(), face),
                Inline::Checkbox { checked } => {
                    self.stray = true;
                    add(out, if *checked { "☑" } else { "☐" }, face);
                }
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
            Block::Paragraph { align, content } => self.paragraph(content, *align),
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
                let text = self.push(text);
                let number = self.body.tasks.len();
                self.body.tasks.insert(text, (number, *checked));
                first = Some(Node::Text(text, Kind::Paragraph, *align));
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
