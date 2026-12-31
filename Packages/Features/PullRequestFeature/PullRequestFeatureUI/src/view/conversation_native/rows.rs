//! The rows of the list. Each top-level block of a comment is one row, so only
//! the blocks near the view are laid out, also inside a very long comment. The
//! first and last rows of a card draw its header and its edges. A line at the
//! side joins the rows of the timeline.

pub(super) mod controls;

use self::controls::{article, button, chevron, named};
use super::{
    super::pictures::face,
    ConversationView, menu,
    model::{Body, RowKind, Shows, Verdict, row::Parts},
    render::Painter,
    slots,
};
use gh_design_system::{Press, icon, radius, row, typography};
use gpui::{AnyElement, Div, FontWeight, Role, SharedString, div, prelude::*, px, white};
use std::ops::Range;

/// The step of a row below another.
const STEP: f32 = 24.;
/// The width of the symbol of a line, which the joining line runs through.
const SYMBOL: f32 = 28.;

/// The number of rows of a card. An empty body keeps one for its header.
pub(super) fn count(body: &Body) -> usize {
    match body.shows {
        Shows::All => body.nodes.len().max(1),
        Shows::Header => 1,
        Shows::Hidden => 0,
    }
}

impl ConversationView {
    pub(super) fn rows(&self, card: usize) -> Range<usize> {
        let start = self.bodies[..card].iter().map(count).sum();
        start..start + self.bodies.get(card).map_or(0, count)
    }

    /// The row that draws a text.
    pub(super) fn row_of(&self, card: usize, text: usize) -> usize {
        let rows = self.rows(card);
        let after = self.bodies.get(card).map_or(0, |body| {
            body.starts.partition_point(|start| *start <= text)
        });
        (rows.start + after.saturating_sub(1)).min(rows.end.saturating_sub(1))
    }

    /// The card and the block of a row.
    pub(super) fn at_row(&self, row: usize) -> Option<(usize, usize)> {
        let mut before = 0;
        self.bodies.iter().enumerate().find_map(|(card, body)| {
            let block = row.checked_sub(before)?;
            before += count(body);
            (row < before).then_some((card, block))
        })
    }
}

pub(super) fn draw(mut painter: Painter<'_, '_>, block: usize) -> AnyElement {
    let body = painter.body;
    if let Some(parts) = &body.head {
        return super::head::draw(painter, parts);
    }
    match &body.row {
        Some(parts) if parts.row.line() => line(&mut painter, parts),
        Some(parts) => card(&mut painter, parts, block),
        None => plain(&mut painter, block),
    }
}

/// A row beside the line that joins the timeline.
fn joined(painter: &Painter<'_, '_>, depth: usize) -> Div {
    let line = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(SYMBOL / 2. - 1.))
        .w(px(2.))
        .bg(painter.p.border);
    div()
        .relative()
        .w_full()
        .pl(px(STEP * depth as f32))
        .child(line)
}

fn word(painter: &Painter<'_, '_>, index: Option<usize>) -> Option<Div> {
    index.map(|index| div().min_w_0().child(painter.text(index, None, false)))
}

/// A commit or an event, on one line.
fn line(painter: &mut Painter<'_, '_>, parts: &Parts) -> AnyElement {
    let p = painter.p;
    painter.color = p.secondary;
    let symbol = if parts.row.kind == RowKind::Commit {
        "commit"
    } else {
        "arrow.triangle.branch"
    };
    let copy = parts
        .copy
        .map(|text| button(painter, text, "Copy commit SHA", "doc.on.doc"));
    let author = &painter.view.authors[painter.card];
    let kind = if parts.row.kind == RowKind::Commit {
        "Commit"
    } else {
        "Event"
    };
    let name = article(kind, &author.name, &author.note);
    let content = row()
        .id(("conversation-line", painter.card))
        .role(Role::Article)
        .aria_label(name)
        .w_full()
        .min_w_0()
        .gap_2()
        .pb_3()
        .text_size(px(typography::TOOLBAR_TITLE))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(SYMBOL))
                .rounded_full()
                .bg(p.content)
                .child(icon(symbol, p.secondary)),
        )
        .children(picture(painter, 20.))
        .child(div().flex_1().min_w_0().children(word(painter, parts.line)))
        .children(word(painter, parts.sha))
        .children(copy);
    joined(painter, parts.row.depth)
        .child(content)
        .into_any_element()
}

/// The picture of an author with its mark.
fn marked(painter: &Painter<'_, '_>, size: f32, verdict: Option<Verdict>) -> Option<Div> {
    let p = painter.p;
    let picture = picture(painter, size)?;
    let mark = verdict.map(|verdict| {
        let (color, symbol) = match verdict {
            Verdict::Approved | Verdict::Resolved => (p.success, "checkmark"),
            Verdict::Changes => (p.danger, "plusminus"),
        };
        div()
            .absolute()
            .right(px(-4.))
            .bottom(px(-4.))
            .flex()
            .items_center()
            .justify_center()
            .size(px(14.))
            .rounded_full()
            .bg(color)
            .child(icon(symbol, white().into()).points(10))
    });
    Some(div().relative().flex_none().child(picture).children(mark))
}

fn bot(painter: &Painter<'_, '_>) -> Option<Div> {
    painter.view.authors[painter.card].bot.then(|| {
        div()
            .px_1()
            .rounded_full()
            .border_1()
            .border_color(painter.p.border)
            .text_size(px(typography::METADATA))
            .child("Bot")
    })
}

/// A header of a card: the parts in a row, on the tinted ground.
fn bar(painter: &Painter<'_, '_>) -> Div {
    let p = painter.p;
    row()
        .w_full()
        .min_w_0()
        .min_h(px(44.))
        .flex_wrap()
        .gap_x_2()
        .px_3()
        .py_1()
        .bg(p.rail)
        .text_size(px(typography::TOOLBAR_TITLE))
        .text_color(p.secondary)
}

/// A comment, a review, the first comment of a thread or a reply.
fn card(painter: &mut Painter<'_, '_>, parts: &Parts, block: usize) -> AnyElement {
    let (p, body) = (painter.p, painter.body);
    let kind = parts.row.kind;
    let open = body.shows == Shows::All;
    let first = block == 0;
    let last = block + 1 >= count(body);
    let threaded = matches!(kind, RowKind::Thread | RowKind::Reply);
    // The rows of a thread are one box.
    let top = first && kind != RowKind::Reply;
    let bottom = last && (!threaded || !open || parts.row.last);
    let round = px(radius::CONTROL);
    let header = first.then(|| {
        let mut toggle = chevron(painter, parts);
        // As on the page, an open card shows its chevron under the pointer.
        let focused = painter
            .view
            .keyboard
            .is_some_and(|(c, t, _)| c == painter.card && Some(t) == parts.chevron);
        if kind == RowKind::Card && open && !focused {
            toggle = toggle.map(|chevron| {
                chevron
                    .opacity(0.)
                    .group_hover("card-header", |style| style.opacity(1.))
            });
        }
        let header = match kind {
            RowKind::Card => {
                let picture = marked(painter, 24., parts.row.verdict);
                Some(
                    bar(painter)
                        .group("card-header")
                        .children(picture)
                        .children(word(painter, parts.name))
                        .children(bot(painter))
                        .children(word(painter, parts.verb))
                        .children(word(painter, parts.time))
                        .child(div().flex_1())
                        .children(word(painter, parts.count))
                        .children(menu::button(painter, &parts.id))
                        .children(toggle),
                )
            }
            RowKind::Thread => Some(
                bar(painter)
                    .children(toggle)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(typography::METADATA))
                            .children(word(painter, parts.path)),
                    )
                    .children(word(painter, parts.state))
                    .children(word(painter, parts.count)),
            ),
            _ => None,
        };
        header.map(|header| named(painter, header, parts))
    });
    let author = (first && open && threaded).then(|| {
        let external = parts
            .external
            .map(|text| button(painter, text, "Open on GitHub", "link.external"));
        let picture = marked(painter, 24., parts.row.verdict);
        let by = &painter.view.authors[painter.card];
        let kind = if kind == RowKind::Reply {
            "Reply"
        } else {
            "Comment"
        };
        row()
            .id(("conversation-comment", painter.card))
            .role(Role::Article)
            .aria_label(article(kind, &by.name, &by.note))
            .w_full()
            .min_w_0()
            .gap_2()
            .px_3()
            .pt_3()
            .text_size(px(typography::TOOLBAR_TITLE))
            .text_color(p.secondary)
            .children(picture)
            .children(word(painter, parts.name))
            // The page marks no bot in a thread.
            .children(word(painter, parts.time))
            .child(div().flex_1())
            .children(external)
            .children(menu::button(painter, &parts.id))
    });
    let content = body
        .nodes
        .get(block)
        .filter(|_| open)
        .map(|node| painter.node(node));
    let end = last && open;
    let notice = (end && body.needs_github).then(|| needs_github(painter));
    let under = end
        .then(|| slots::under_comment(painter, &parts.id))
        .flatten();
    let footer = (end && threaded && parts.row.last).then(|| {
        let mut actions: Vec<_> = word(painter, parts.more)
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect();
        actions.extend(slots::thread_end(painter, &parts.row.thread));
        actions
    });
    let footer = footer.filter(|actions| !actions.is_empty()).map(|actions| {
        row()
            .w_full()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(p.border)
            .bg(p.rail)
            .text_size(px(typography::TOOLBAR_TITLE))
            .children(actions)
    });
    let has_content = content.is_some() || notice.is_some() || under.is_some();
    let ruled = has_content || author.is_some();
    let card = div()
        .w_full()
        .bg(p.content)
        .border_color(p.border)
        .border_l_1()
        .border_r_1()
        .when(first && kind == RowKind::Reply, |view| view.border_t_1())
        .when(top, |view| view.border_t_1().rounded_t(round))
        .when(bottom, |view| view.border_b_1().rounded_b(round))
        .children(header.flatten().map(|header| {
            header
                .when(top, |view| view.rounded_t(round))
                .when(ruled, |view| view.border_b_1().border_color(p.border))
        }))
        .children(author)
        .when(has_content, |view| {
            view.child(
                div()
                    .pr_4()
                    .pl(px(if threaded { 48. } else { 16. }))
                    .when(first, |view| view.pt(px(if threaded { 8. } else { 16. })))
                    // The space between blocks, and below the last one.
                    .pb_4()
                    .children(content)
                    .children(notice)
                    .children(under),
            )
        })
        .children(footer);
    joined(painter, parts.row.depth)
        .when(bottom, |view| view.pb_3())
        .child(div().relative().child(card))
        .into_any_element()
}

fn needs_github(painter: &Painter<'_, '_>) -> Div {
    div()
        .pt_4()
        .text_size(px(typography::METADATA))
        .text_color(painter.p.secondary)
        .child("Math and diagrams can be viewed on GitHub.")
}

/// The description, and the comments of a thread in the Comments section.
fn plain(painter: &mut Painter<'_, '_>, block: usize) -> AnyElement {
    // A thread card of Files changed draws its comments here, each with its own actions.
    let id = painter.view.authors[painter.card].id.clone();
    let menu = (block == 0).then(|| menu::button(painter, &id)).flatten();
    let under = (block + 1 >= count(painter.body))
        .then(|| slots::under_comment(painter, &id))
        .flatten();
    let (p, body) = (painter.p, painter.body);
    let (first, last) = (block == 0, block + 1 >= count(body));
    let round = px(radius::CONTROL);
    // In the list only the description is drawn here. Inside another view a
    // whole comment has its name already.
    let listed = !painter.view.flow;
    let header = first.then(|| {
        let picture = picture(painter, 24.);
        let author = &painter.view.authors[painter.card];
        let name = article("Description", &author.name, &author.note);
        bar(painter)
            .id(("conversation-description", painter.card))
            .when(listed, |view| view.role(Role::Article).aria_label(name))
            .py_2()
            .border_b_1()
            .border_color(p.border)
            .rounded_t(round)
            .children(picture)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.foreground)
                    .child(author.name.clone()),
            )
            .children(bot(painter))
            .child(time(painter, &id, &author.note))
            .child(div().flex_1())
            .children(menu)
    });
    let content = body.nodes.get(block).map(|node| painter.node(node));
    let notice = (last && body.needs_github).then(|| needs_github(painter));
    if painter.view.flow {
        // The card around the thread has the edges, so a comment has none.
        return div()
            .w_full()
            .px_3()
            .pt_2()
            .children(header.map(|header| {
                header
                    .px_0()
                    .pt_0()
                    .border_b_0()
                    .bg(gpui::transparent_black())
            }))
            .children(content)
            .children(notice)
            .children(under)
            .into_any_element();
    }
    div()
        .when(last, |view| view.pb_3())
        .child(
            div()
                .w_full()
                .bg(p.content)
                .border_color(p.border)
                .border_l_1()
                .border_r_1()
                .when(first, |view| view.border_t_1().rounded_t(round))
                .when(last, |view| view.border_b_1().rounded_b(round))
                .children(header)
                .child(
                    div()
                        .px_4()
                        .pb_4()
                        .when(first, |view| view.pt_4())
                        .children(content)
                        .children(notice)
                        .children(under),
                ),
        )
        .into_any_element()
}

/// The time of a comment of a thread. Where the menu has a permalink, it opens GitHub.
fn time(painter: &mut Painter<'_, '_>, comment: &str, note: &str) -> AnyElement {
    let menu = painter.view.answers.menus.get(comment);
    let url = menu
        .filter(|menu| menu.permalink)
        .and_then(|menu| menu.url.clone());
    let Some(url) = url else {
        return div().child(note.to_owned()).into_any_element();
    };
    let p = painter.p;
    let open = painter.view.open.clone();
    let address = format!("{}{url}", super::BROWSER);
    let link = div()
        .id(SharedString::from(format!("viewer-comment-time:{comment}")))
        .role(Role::Link)
        .aria_label(format!("Open comment on GitHub, {note}"))
        .tab_index(0)
        .rounded(px(radius::BUTTON))
        .border_1()
        .border_color(p.accent.opacity(0.))
        .focus_visible(|style| style.border_color(p.accent))
        .cursor_pointer()
        .underline()
        .text_decoration_color(p.border)
        .child(note.to_owned());
    let press = (open.clone(), address.clone());
    let link =
        link.on_click(move |_, _, cx| open(&address, cx))
            .on_action(move |_: &Press, _, cx| {
                cx.stop_propagation();
                (press.0)(&press.1, cx);
            });
    super::slots::tabbed(link).into_any_element()
}

/// The picture of the author of a card or a line, if it names one.
fn picture(painter: &Painter<'_, '_>, size: f32) -> Option<Div> {
    let author = &painter.view.authors[painter.card];
    let view = painter.view;
    (!author.name.is_empty()).then(|| {
        face(
            &view.pictures,
            &author.name,
            author.avatar.as_ref(),
            size,
            painter.p,
        )
    })
}
