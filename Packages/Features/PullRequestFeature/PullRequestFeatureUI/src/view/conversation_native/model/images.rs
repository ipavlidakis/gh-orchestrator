//! Splits a paragraph around the pictures that the view shows.

use super::{Builder, Face, Kind, Node, Text, add};
use gh_backend::public_pictures::shows;
use pull_request_feature_core::html::{Align, Inline};

#[derive(Debug)]
pub(in super::super) enum Piece {
    Text(usize),
    /// The empty text of the picture. It holds its link, and its Tab position.
    Image(usize),
}

#[derive(Debug)]
pub(in super::super) struct Picture {
    pub source: String,
    pub alt: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

enum Part<'a> {
    Run(Vec<&'a Inline>, Option<&'a str>),
    Picture(Picture, String),
}

/// Whether an item is a picture to show, or holds one.
fn holds(item: &Inline) -> bool {
    match item {
        Inline::Image {
            url: Some(url),
            emoji: false,
            ..
        } => shows(url).is_some(),
        Inline::Link { content, .. } | Inline::Styled { content, .. } => content.iter().any(holds),
        _ => false,
    }
}

fn split<'a>(content: &'a [Inline], link: Option<&'a str>, parts: &mut Vec<Part<'a>>) {
    for item in content {
        match item {
            Inline::Image {
                alt,
                url: Some(url),
                width,
                height,
                ..
            } if holds(item) => {
                let picture = Picture {
                    source: url.clone(),
                    alt: alt.clone(),
                    width: *width,
                    height: *height,
                };
                // A picture without a link opens itself in the browser.
                parts.push(Part::Picture(picture, link.unwrap_or(url).to_owned()));
            }
            Inline::Link { url, content } if holds(item) => split(content, Some(url), parts),
            Inline::Styled { content, .. } if holds(item) => split(content, link, parts),
            _ => match parts.last_mut() {
                Some(Part::Run(run, to)) if *to == link => run.push(item),
                _ => parts.push(Part::Run(vec![item], link)),
            },
        }
    }
}

/// Spaces and line ends between pictures need no text of their own.
fn blank(run: &[&Inline]) -> bool {
    run.iter().all(|item| match item {
        Inline::Text(value) => value.trim().is_empty(),
        Inline::Break => true,
        _ => false,
    })
}

impl Builder {
    pub(super) fn paragraph(&mut self, content: &[Inline], align: Option<Align>) -> Node {
        let plain = Face::default();
        if !content.iter().any(holds) {
            return Node::Text(self.line(content, plain), Kind::Paragraph, align);
        }
        let mut parts = Vec::new();
        split(content, None, &mut parts);
        let mut pieces = Vec::new();
        for part in parts {
            match part {
                Part::Run(run, _) if blank(&run) => continue,
                Part::Run(run, link) => {
                    let mut text = Text::default();
                    for item in run {
                        self.inline(std::slice::from_ref(item), plain, &mut text);
                    }
                    if let Some(url) = link
                        && !text.text.is_empty()
                    {
                        text.links = vec![(0..text.text.len(), url.to_owned())];
                    }
                    pieces.push(Piece::Text(self.push(text)));
                }
                Part::Picture(picture, link) => {
                    let text = Text {
                        links: vec![(0..0, link)],
                        ..Default::default()
                    };
                    let index = self.push(text);
                    self.body.images.insert(index, picture);
                    pieces.push(Piece::Image(index));
                }
            }
            // The parts of one paragraph copy without a break between them.
            self.next = Some("");
        }
        self.next = None;
        Node::Flow(pieces, align)
    }
}

/// A name in place of a picture, which opens its address.
pub(super) fn linked(out: &mut Text, name: &str, url: Option<&String>, face: Face) {
    let start = out.text.len();
    add(out, name, face);
    if let Some(url) = url
        && !url.starts_with('#')
    {
        // An outer link already covers its content.
        out.links.push((start..out.text.len(), url.clone()));
    }
}

#[cfg(test)]
mod tests;
