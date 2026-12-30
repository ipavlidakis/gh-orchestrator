//! What a row of the page is, and the texts of its header. The core decides the
//! rows; this view draws them.

use super::{Body, Builder, Face, Kind, Node, Source, Text};

/// In place of the number of a `details`: the card itself opens and closes.
pub(in super::super) const CARD: usize = usize::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RowKind {
    /// A comment or a review.
    #[default]
    Card,
    /// The first comment of a review thread, below the header of the thread.
    Thread,
    Reply,
    Commit,
    Event,
}

/// The mark on the picture of an author.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Approved,
    Changes,
    Resolved,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    /// How many rows are above this one.
    pub depth: usize,
    pub parent: Option<String>,
    /// Whether a card or thread starts open.
    pub open: bool,
    /// The page of the comment or commit on GitHub.
    pub url: Option<String>,
    pub author_url: Option<String>,
    /// What the author did.
    pub verb: String,
    /// The conversations of a review, or the replies of a thread.
    pub count: usize,
    pub verdict: Option<Verdict>,
    /// The thread of a thread row or reply, its file and line, and its state.
    pub thread: String,
    pub path: String,
    pub state: String,
    /// The last comment of its thread.
    pub last: bool,
    pub more: bool,
}

impl Row {
    pub fn line(&self) -> bool {
        matches!(self.kind, RowKind::Commit | RowKind::Event)
    }

    /// Whether the header can hide the rest.
    pub fn collapses(&self, has_body: bool) -> bool {
        match self.kind {
            RowKind::Card => has_body || self.count > 0,
            RowKind::Thread => true,
            _ => false,
        }
    }
}

/// How much of a card the view shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) enum Shows {
    #[default]
    All,
    /// Closed: the header only.
    Header,
    /// Below a closed row.
    Hidden,
}

/// The texts of the parts of a row, where it has them.
#[derive(Debug, Default)]
pub(in super::super) struct Parts {
    pub row: Row,
    pub id: String,
    /// The stop that opens and closes.
    pub chevron: Option<usize>,
    pub name: Option<usize>,
    pub verb: Option<usize>,
    pub time: Option<usize>,
    pub count: Option<usize>,
    pub path: Option<usize>,
    pub state: Option<usize>,
    /// Opens the comment on GitHub.
    pub external: Option<usize>,
    /// The line of a commit or an event.
    pub line: Option<usize>,
    pub sha: Option<usize>,
    pub copy: Option<usize>,
    pub more: Option<usize>,
}

/// Addresses of the controls of a row. A comment cannot write one: the parser
/// keeps only web and mail links.
pub(in super::super) const THREAD: &str = "thread:";
pub(in super::super) const REPLIES: &str = "replies:";

const MUTED: Face = Face {
    muted: true,
    ..Face::PLAIN
};
/// A link in the colour of the text around it.
const QUIET: Face = Face {
    quiet: true,
    ..MUTED
};
/// A time: a secondary link with a line below it.
const TIME: Face = Face {
    underline: true,
    ..QUIET
};
/// A name: bold, and a link that looks as text.
const NAME: Face = Face {
    bold: true,
    strong: true,
    quiet: true,
    ..Face::PLAIN
};

impl Builder {
    /// One text of a header. An empty one with a link is the place of a button.
    fn part(
        &mut self,
        before: &'static str,
        parts: &[(&str, Face)],
        link: Option<(usize, String)>,
    ) -> usize {
        let mut text = Text::default();
        for (part, face) in parts {
            let start = text.text.len();
            text.text.push_str(part);
            text.faces.push((start..text.text.len(), *face));
        }
        if let Some((length, url)) = link {
            if url.starts_with("copy:") || url.starts_with(THREAD) || url.starts_with(REPLIES) {
                self.body.actions.insert(url.clone());
            }
            text.links.push((0..length, url));
        }
        self.next = Some(before);
        self.push(text)
    }

    fn word(&mut self, word: &str, face: Face, url: Option<String>) -> usize {
        let link = url.map(|url| (word.len(), url));
        self.part(" ", &[(word, face)], link)
    }

    /// The header of a row, before the texts of its body.
    pub(super) fn header(&mut self, source: &Source, row: &Row) -> Parts {
        let mut parts = Parts {
            row: row.clone(),
            id: source.id.clone(),
            ..Default::default()
        };
        if row.line() {
            self.line_parts(source, row, &mut parts);
            return parts;
        }
        let thread = format!("{THREAD}{}", row.thread);
        let has_body = !source.html.is_empty() || !source.markdown.is_empty();
        if row.collapses(has_body) {
            let chevron = self.part("\n\n", &[], None);
            self.body.summaries.insert(chevron, CARD);
            parts.chevron = Some(chevron);
        }
        if row.kind == RowKind::Thread {
            parts.path = Some(self.part("", &[(&row.path, QUIET)], Some((row.path.len(), thread))));
            parts.state = Some(self.word(&row.state, MUTED, None));
            if row.count > 0 {
                let replies = if row.count == 1 { "reply" } else { "replies" };
                parts.count = Some(self.word(&format!("{} {replies}", row.count), MUTED, None));
            }
            // A closed thread hides its first comment too.
            self.within = vec![CARD];
        }
        let link = |url: &Option<String>| url.clone().map(|url| (source.author.len(), url));
        // The page puts a line below a name in a thread, not on a card.
        let name = Face {
            underline: row.kind != RowKind::Card && row.author_url.is_some(),
            ..NAME
        };
        parts.name = Some(self.part("\n\n", &[(&source.author, name)], link(&row.author_url)));
        if !row.verb.is_empty() {
            parts.verb = Some(self.word(&row.verb, MUTED, None));
        }
        let time_url = match row.kind {
            RowKind::Card => row.url.clone(),
            _ => Some(format!("{THREAD}{}", row.thread)),
        };
        // The time of a card and the icon are permalinks: they open GitHub.
        self.body.actions.extend(row.url.clone());
        let face = if time_url.is_some() { TIME } else { MUTED };
        parts.time = Some(self.word(&source.note, face, time_url));
        if row.kind == RowKind::Card && row.count > 0 {
            let noun = if row.count == 1 {
                "conversation"
            } else {
                "conversations"
            };
            parts.count = Some(self.word(&format!("{} {noun}", row.count), MUTED, None));
        } else if row.kind != RowKind::Card {
            parts.external = row
                .url
                .clone()
                .map(|url| self.part("", &[], Some((0, url))));
        }
        parts
    }

    fn line_parts(&mut self, source: &Source, row: &Row, parts: &mut Parts) {
        let time = format!(" {}", source.note);
        if row.kind == RowKind::Commit {
            let message = source.markdown.as_str();
            let link = row.url.clone().map(|url| (message.len(), url));
            let time = format!(" · {}", source.note);
            parts.line = Some(self.part("\n\n", &[(message, QUIET), (&time, MUTED)], link));
            let sha: String = source.id.chars().take(7).collect();
            let code = Face { code: true, ..TIME };
            parts.sha = Some(self.word(&sha, code, row.url.clone()));
            parts.copy = Some(self.part("", &[], Some((0, format!("copy:{}", source.id)))));
        } else {
            let link = row.author_url.clone().map(|url| (source.author.len(), url));
            let words = format!(" {}{time}", row.verb);
            let text = [(source.author.as_str(), NAME), (words.as_str(), MUTED)];
            parts.line = Some(self.part("\n\n", &text, link));
        }
    }

    /// The link below a thread that has more replies than are loaded.
    pub(super) fn more(&mut self, row: &Row) -> usize {
        let word = "Load more replies";
        let url = format!("{REPLIES}{}", row.thread);
        self.within = if row.kind == RowKind::Thread {
            vec![CARD]
        } else {
            Vec::new()
        };
        // Grey text, as the footer of the page draws it.
        self.part("\n\n", &[(word, QUIET)], Some((word.len(), url)))
    }
}

/// A commit or an event is one line, with no body.
pub(super) fn line_body(mut builder: Builder, parts: Parts) -> Body {
    let line = parts.line.unwrap_or_default();
    builder.body.nodes = vec![Node::Text(line, Kind::Paragraph, None)];
    builder.body.starts = vec![0];
    builder.body.row = Some(Box::new(parts));
    builder.body
}
