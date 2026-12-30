//! The header of the Conversation, above the description: the title, the state
//! and branches, and the status card. It is the first row, so it scrolls with
//! the comments, and its texts select, copy and take Tab as theirs do.

use super::model::{Body, Face, Kind, Node, Text};
use pull_request_feature_core::document::Subtitle;
use serde_json::Value;

mod draw;
pub(super) use draw::draw;

#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub title: String,
    pub number: u64,
    /// The viewer may change the title.
    pub rename: bool,
    pub line: Subtitle,
    /// A branch name and the page that shows its tree.
    pub base: (String, String),
    pub head: (String, String),
    /// The status card as the core states it, or null.
    pub status: Value,
}

/// A copy button and a tile are not texts. Their addresses start with these.
pub(super) const COPY: &str = "copy:";
pub(super) const SECTION: &str = "section:";
/// The button of the status card. The title of its action follows.
pub(super) const ACTION: &str = "action:";
/// The pencil beside the title.
pub(super) const RENAME: &str = "rename:";

/// Where each part of the header is in the texts of its body.
#[derive(Debug)]
pub(super) struct Parts {
    pub head: Head,
    pub title: usize,
    pub rename: Option<usize>,
    pub line: usize,
    pub base: usize,
    pub copy_base: usize,
    pub from: usize,
    pub branch: usize,
    pub copy_branch: usize,
    pub time: Option<usize>,
    pub status: Option<Status>,
}

#[derive(Debug)]
pub(super) struct Status {
    pub title: usize,
    pub reason: usize,
    pub action: Option<usize>,
    pub tiles: Vec<Tile>,
}

#[derive(Debug)]
pub(super) struct Tile {
    pub title: usize,
    pub text: usize,
    pub note: Option<usize>,
}

const MUTED: Face = Face {
    muted: true,
    ..Face::PLAIN
};
const BOLD: Face = Face {
    bold: true,
    ..Face::PLAIN
};

/// A link that looks as the text around it.
const QUIET: Face = Face {
    quiet: true,
    ..Face::PLAIN
};

pub(super) fn body(head: &Head) -> Body {
    let mut texts = Vec::new();
    let mut push = |before, parts: &[(&str, Face)], link: Option<(usize, usize, String)>| {
        let mut text = Text {
            before,
            ..Default::default()
        };
        for (part, face) in parts {
            let start = text.text.len();
            text.text.push_str(part);
            text.faces.push((start..text.text.len(), *face));
        }
        if let Some((start, end, url)) = link {
            text.links.push((start..end, url));
        }
        texts.push(text);
        texts.len() - 1
    };
    let whole = |part: &str, url: String| Some((0, part.len(), url));

    let number = format!(" #{}", head.number);
    let title = push("", &[(&head.title, BOLD), (&number, MUTED)], None);
    let rename = head
        .rename
        .then(|| push("", &[], Some((0, 0, RENAME.into()))));
    let line = &head.line;
    let words = format!("{} into", line.words);
    let line_text = match &line.actor {
        Some(actor) => {
            let strong = Face {
                bold: true,
                strong: true,
                quiet: true,
                ..Face::PLAIN
            };
            let words = format!(" {words}");
            let link = actor.url.clone().and_then(|url| whole(&actor.login, url));
            push("\n", &[(&actor.login, strong), (&words, Face::PLAIN)], link)
        }
        None => push("\n", &[(&words, Face::PLAIN)], None),
    };
    let chip = Face {
        code: true,
        quiet: true,
        ..Face::PLAIN
    };
    let (base_name, base_url) = &head.base;
    let base = push(
        " ",
        &[(base_name, chip)],
        whole(base_name, base_url.clone()),
    );
    // An empty link gives the button its place in the Tab order.
    let copy = |name: &str| Some((0, 0, format!("{COPY}{name}")));
    let copy_base = push("", &[], copy(base_name));
    let from = push(" ", &[("from", Face::PLAIN)], None);
    let (name, url) = &head.head;
    let branch = push(" ", &[(name, chip)], whole(name, url.clone()));
    let copy_branch = push("", &[], copy(name));
    let time = line
        .time
        .as_ref()
        .map(|time| push(" ", &[(time, Face::PLAIN)], None));

    let status = &head.status;
    let status = status.is_object().then(|| {
        let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let title = push("\n\n", &[(&word(&status["title"]), BOLD)], None);
        let reason = push("\n", &[(&word(&status["reason"]), Face::PLAIN)], None);
        // The drawn viewer only opens pages of GitHub. The other actions are
        // not drawn, because it cannot run them yet.
        let action = Some(&status["action"])
            .filter(|action| action["browser"] == true)
            .map(|action| {
                let link = format!("{ACTION}{}", word(&action["title"]));
                push("", &[], Some((0, 0, link)))
            });
        let tiles = status["tiles"].as_array().into_iter().flatten();
        let tiles = tiles
            .map(|tile| {
                let name = word(&tile["title"]);
                let link = tile["section"]
                    .as_str()
                    .and_then(|section| whole(&name, format!("{SECTION}{section}")));
                let face = Face {
                    bold: true,
                    ..QUIET
                };
                Tile {
                    title: push("\n", &[(&name, face)], link),
                    text: push(" ", &[(&word(&tile["text"]), Face::PLAIN)], None),
                    note: tile["note"]
                        .as_str()
                        .map(|note| push(" ", &[(note, Face::PLAIN)], None)),
                }
            })
            .collect();
        Status {
            title,
            reason,
            action,
            tiles,
        }
    });

    Body {
        nodes: vec![Node::Text(0, Kind::Paragraph, None)],
        texts,
        starts: vec![0],
        head: Some(Box::new(Parts {
            head: head.clone(),
            title,
            rename,
            line: line_text,
            base,
            copy_base,
            from,
            branch,
            copy_branch,
            time,
            status,
        })),
        ..Default::default()
    }
}
