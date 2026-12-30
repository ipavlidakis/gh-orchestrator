//! The selection as HTML, so that a paste into a mail or a note keeps links,
//! lists, tables and code.

use super::super::model::{Body, Face, Kind, Node, Text};
use super::Selection;
use std::{collections::HashMap, fmt::Write as _, ops::Range};

const HEAD: &str = "<meta charset=\"utf-8\"><div style=\"font-family: -apple-system, sans-serif\">";

/// An element around texts. `id` tells two elements of one name apart.
#[derive(Clone)]
struct Tag {
    id: usize,
    name: &'static str,
    attributes: String,
}

/// The element of one text. `Bare` stands in the element around it.
#[derive(Clone, Copy, Default, PartialEq)]
enum Leaf {
    #[default]
    Paragraph,
    Heading(u8),
    Pre,
    Bare,
}

#[derive(Clone, Default)]
struct Place {
    path: Vec<Tag>,
    leaf: Leaf,
    /// The box of a task item.
    task: Option<bool>,
}

/// Where each text of the body nodes stands.
#[derive(Default)]
struct Places {
    texts: HashMap<usize, Place>,
    path: Vec<Tag>,
    ids: usize,
}

impl Places {
    fn inside(&mut self, name: &'static str, attributes: String, run: impl FnOnce(&mut Self)) {
        self.ids += 1;
        let id = self.ids;
        self.path.push(Tag {
            id,
            name,
            attributes,
        });
        run(self);
        self.path.pop();
    }

    fn put(&mut self, text: usize, leaf: Leaf) {
        let path = self.path.clone();
        let task = None;
        self.texts.insert(text, Place { path, leaf, task });
    }

    /// `bare` is set in an item or a cell, where a paragraph has no element.
    fn walk(&mut self, nodes: &[Node], bare: bool) {
        use super::super::model::Piece;
        for node in nodes {
            match node {
                Node::Text(text, Kind::Heading(level), _) => {
                    self.put(*text, Leaf::Heading(*level));
                }
                Node::Text(text, Kind::Paragraph, _) => {
                    self.put(*text, if bare { Leaf::Bare } else { Leaf::Paragraph });
                }
                Node::Flow(pieces, _) => self.inside("p", String::new(), |places| {
                    for piece in pieces {
                        let (Piece::Text(text) | Piece::Image(text)) = piece;
                        places.put(*text, Leaf::Bare);
                    }
                }),
                Node::Code(text) | Node::Snippet(text, _) => self.put(*text, Leaf::Pre),
                Node::Quote(content) | Node::Alert(_, content) => {
                    self.inside("blockquote", String::new(), |places| {
                        places.walk(content, false);
                    });
                }
                Node::List(items) => {
                    let number = items.first().and_then(|item| item.marker.strip_suffix('.'));
                    let (name, attributes) = match number {
                        Some("1") => ("ol", String::new()),
                        Some(start) => ("ol", format!(" start=\"{start}\"")),
                        None => ("ul", String::new()),
                    };
                    self.inside(name, attributes, |places| {
                        for item in items {
                            places.inside("li", String::new(), |places| {
                                places.walk(&item.content, true);
                                if let (Some(done), Some(Node::Text(text, ..))) =
                                    (item.task, item.content.first())
                                    && let Some(place) = places.texts.get_mut(text)
                                {
                                    place.task = Some(done);
                                }
                            });
                        }
                    });
                }
                Node::Table { rows } => self.inside("table", String::new(), |places| {
                    for row in rows {
                        places.inside("tr", String::new(), |places| {
                            for cell in row {
                                let name = if cell.header { "th" } else { "td" };
                                places.inside(name, String::new(), |places| {
                                    places.walk(&cell.content, true);
                                });
                            }
                        });
                    }
                }),
                Node::Details {
                    summary, content, ..
                } => {
                    self.put(*summary, Leaf::Paragraph);
                    self.walk(content, false);
                }
                Node::Rule => {}
            }
        }
    }
}

impl Selection {
    /// The selection that `copied` returns as plain text, as HTML.
    pub fn html(&self, bodies: &[Body], shown: impl Fn(usize, &[usize]) -> bool) -> String {
        // Without the charset, a reader takes the pasteboard for Latin-1, and
        // without a font it takes a serif one.
        let mut out = String::from(HEAD);
        let mut open: Vec<Tag> = Vec::new();
        let mut places = Places::default();
        let mut last = None;
        let mut bare = false;
        for (card, index, range) in self.parts(bodies, shown) {
            if last != Some(card) {
                close(&mut out, &mut open, 0);
                places.texts.clear();
                places.walk(&bodies[card].nodes, false);
                last = Some(card);
                bare = false;
            }
            let place = places.texts.get(&index).cloned().unwrap_or_default();
            let kept = open
                .iter()
                .zip(&place.path)
                .take_while(|(a, b)| a.id == b.id)
                .count();
            if kept < open.len() || kept < place.path.len() {
                close(&mut out, &mut open, kept);
                for tag in &place.path[kept..] {
                    let _ = write!(out, "<{}{}>", tag.name, tag.attributes);
                    open.push(tag.clone());
                }
                bare = false;
            }
            // Two texts in one item or cell stand on two lines. The texts
            // around a picture run on.
            if bare && place.leaf == Leaf::Bare && open.last().is_some_and(|t| t.name != "p") {
                out.push_str("<br>");
            }
            bare = place.leaf == Leaf::Bare;
            let element = match place.leaf {
                Leaf::Paragraph => Some("p".to_owned()),
                Leaf::Heading(level) => Some(format!("h{}", level.clamp(1, 6))),
                Leaf::Pre => Some("pre".to_owned()),
                Leaf::Bare => None,
            };
            if let Some(element) = &element {
                let _ = write!(out, "<{element}>");
            }
            if let Some(done) = place.task {
                out.push_str(if done { "☑ " } else { "☐ " });
            }
            let body = &bodies[card];
            match body.images.get(&index) {
                // A link: the address of a private picture expires.
                Some(picture) => {
                    let name = if picture.alt.is_empty() {
                        "image"
                    } else {
                        &picture.alt
                    };
                    anchor(&mut out, &picture.source);
                    escape(&mut out, name, false);
                    out.push_str("</a>");
                }
                None => inline(&mut out, body, &body.texts[index], range, place.leaf),
            }
            if let Some(element) = &element {
                let _ = write!(out, "</{element}>");
            }
        }
        close(&mut out, &mut open, 0);
        out.push_str("</div>");
        out
    }
}

fn close(out: &mut String, open: &mut Vec<Tag>, keep: usize) {
    while open.len() > keep {
        if let Some(tag) = open.pop() {
            let _ = write!(out, "</{}>", tag.name);
        }
    }
}

/// The bytes of one text, with its styles and links.
fn inline(out: &mut String, body: &Body, text: &Text, range: Range<usize>, leaf: Leaf) {
    let mut cuts = vec![range.start, range.end];
    let styled = text.faces.iter().map(|(at, _)| at);
    for at in styled.chain(text.links.iter().map(|(at, _)| at)) {
        cuts.extend([at.start, at.end].into_iter().filter(|c| range.contains(c)));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let pre = leaf == Leaf::Pre;
    let mut link: Option<&str> = None;
    for pair in cuts.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        // A control of the view and a place in the body are not addresses.
        let here = text
            .links
            .iter()
            .find(|(at, _)| at.contains(&start))
            .map(|(_, url)| url.as_str())
            .filter(|url| !body.actions.contains(*url) && web(url));
        if here != link {
            if link.is_some() {
                out.push_str("</a>");
            }
            if let Some(url) = here {
                anchor(out, url);
            }
            link = here;
        }
        let face = text.faces.iter().find(|(at, _)| at.contains(&start));
        let face = face.map_or(Face::PLAIN, |(_, face)| *face);
        let tags = [
            (face.bold && !matches!(leaf, Leaf::Heading(_)), "b"),
            (face.italic, "i"),
            (face.strike, "s"),
            (face.underline && here.is_none(), "u"),
            (face.code && !pre, "code"),
        ];
        for (_, tag) in tags.iter().filter(|(on, _)| *on) {
            let _ = write!(out, "<{tag}>");
        }
        escape(out, &text.text[start..end], !pre);
        for (_, tag) in tags.iter().rev().filter(|(on, _)| *on) {
            let _ = write!(out, "</{tag}>");
        }
    }
    if link.is_some() {
        out.push_str("</a>");
    }
}

fn web(url: &str) -> bool {
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}

fn anchor(out: &mut String, url: &str) {
    out.push_str("<a href=\"");
    escape(out, url, false);
    out.push_str("\">");
}

fn escape(out: &mut String, text: &str, breaks: bool) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' if breaks => out.push_str("<br>"),
            other => out.push(other),
        }
    }
}

#[cfg(test)]
mod tests;
