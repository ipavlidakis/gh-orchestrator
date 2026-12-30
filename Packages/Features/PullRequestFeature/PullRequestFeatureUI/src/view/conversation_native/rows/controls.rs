//! The buttons of a row, and the name of its header.

use super::super::{
    ConversationView,
    model::{RowKind, Shows, Verdict, row::Parts},
    render::{Painter, key},
};
use gh_design_system::{icon, radius};
use gpui::{Div, ElementId, Role, Stateful, Window, div, prelude::*, px};

/// A button that stands for an empty text, which holds its place in the Tab
/// order.
pub(super) fn button(
    painter: &mut Painter<'_, '_>,
    text: usize,
    label: &'static str,
    symbol: &'static str,
) -> Stateful<Div> {
    let (card, p) = (painter.card, painter.p);
    let summary = painter.body.summaries.get(&text).copied();
    let url = painter.body.texts[text].links.first().map(|l| l.1.clone());
    let focused = painter
        .view
        .keyboard
        .is_some_and(|(c, t, _)| (c, t) == (card, text));
    let click =
        painter
            .cx
            .listener(move |view: &mut ConversationView, _, _: &mut Window, cx| {
                match (summary, &url) {
                    (Some(details), _) => view.toggle(card, details, cx),
                    (None, Some(url)) => view.follow(card, url, cx),
                    (None, None) => {}
                }
            });
    div()
        .id(ElementId::NamedInteger(
            "conversation-control".into(),
            key(card, text),
        ))
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(px(radius::BUTTON))
        .cursor_pointer()
        .border_2()
        .border_color(if focused {
            p.accent
        } else {
            p.accent.opacity(0.)
        })
        .child(icon(symbol, p.secondary))
        .on_click(click)
}

pub(super) fn chevron(painter: &mut Painter<'_, '_>, parts: &Parts) -> Option<Stateful<Div>> {
    let text = parts.chevron?;
    let open = painter.body.shows == Shows::All;
    let (label, symbol) = if open {
        ("Collapse", "chevron.down")
    } else {
        ("Expand", "chevron.right")
    };
    Some(button(painter, text, label, symbol).aria_expanded(open))
}

/// What a header, a line or a comment is, by whom and when. A screen reader
/// hears where each begins.
pub(in super::super) fn article(kind: &str, author: &str, time: &str) -> String {
    let mut name = kind.to_owned();
    if !author.is_empty() {
        name = format!("{name} by {author}");
    }
    if !time.is_empty() {
        name = format!("{name}, {time}");
    }
    name
}

/// The header of a card or thread, with a name that says what it is.
pub(super) fn named(painter: &Painter<'_, '_>, header: Div, parts: &Parts) -> Stateful<Div> {
    let author = &painter.view.authors[painter.card];
    let row = &parts.row;
    let kind = match row.kind {
        RowKind::Thread => "Review thread",
        // Only a review says what its author did.
        _ if row.verb.is_empty() => "Comment",
        _ => "Review",
    };
    let mut name = article(kind, &author.name, &author.note);
    if row.kind == RowKind::Thread {
        name = format!("{name}, {}, {}", row.path, row.state);
    }
    name.push_str(match row.verdict {
        Some(Verdict::Approved) => ", approved",
        Some(Verdict::Changes) => ", changes requested",
        Some(Verdict::Resolved) => ", all conversations resolved or outdated",
        None => "",
    });
    header
        .id(ElementId::NamedInteger(
            "conversation-card".into(),
            painter.card as u64,
        ))
        .role(Role::Article)
        .aria_label(name)
}
