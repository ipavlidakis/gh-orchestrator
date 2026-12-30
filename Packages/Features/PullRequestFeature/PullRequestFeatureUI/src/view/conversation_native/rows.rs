//! The rows of the list. Each top-level block of a comment is one row, so only
//! the blocks near the view are laid out, also inside a very long comment. The
//! first and last rows of a card draw its header and its edges.

use super::{super::pictures::face, ConversationView, model::Body, render::Painter};
use gh_design_system::{icon, radius, row, typography};
use gpui::{AnyElement, Div, FontWeight, div, prelude::*, px};
use std::ops::Range;

/// The number of rows of a card. An empty body keeps one for its header.
pub(super) fn count(body: &Body) -> usize {
    body.nodes.len().max(1)
}

impl ConversationView {
    pub(super) fn rows(&self, card: usize) -> Range<usize> {
        let start = self.bodies[..card].iter().map(count).sum();
        start..start + self.bodies.get(card).map_or(0, count)
    }

    /// The row that draws a text.
    pub(super) fn row_of(&self, card: usize, text: usize) -> usize {
        let after = self.bodies.get(card).map_or(0, |body| {
            body.starts.partition_point(|start| *start <= text)
        });
        self.rows(card).start + after.saturating_sub(1)
    }

    /// The card and the block of a row.
    pub(super) fn at_row(&self, row: usize) -> Option<(usize, usize)> {
        let mut before = 0;
        self.bodies.iter().enumerate().find_map(|(card, body)| {
            let block = row - before;
            before += count(body);
            (row < before).then_some((card, block))
        })
    }
}

pub(super) fn draw(mut painter: Painter<'_, '_>, block: usize) -> AnyElement {
    let p = painter.p;
    let body = painter.body;
    if let Some(parts) = &body.head {
        return super::head::draw(painter, parts);
    }
    if let Some(symbol) = body.event {
        painter.color = p.secondary;
        return row()
            .w_full()
            .items_start()
            .gap_2()
            .px_4()
            .pb_3()
            .text_size(px(typography::TOOLBAR_TITLE))
            .child(
                div()
                    .flex_none()
                    .w_7()
                    .flex()
                    .justify_center()
                    .child(icon(symbol, p.secondary)),
            )
            .children(picture(&painter, 16.))
            .child(div().flex_1().min_w_0().child(painter.text(0, None, false)))
            .into_any_element();
    }
    let (first, last) = (block == 0, block + 1 >= count(body));
    let round = px(radius::CONTROL);
    let header = first.then(|| {
        let author = &painter.view.authors[painter.card];
        let face = picture(&painter, 20.);
        row()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .gap_x_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(p.border)
            .rounded_t(round)
            .bg(p.foreground.opacity(0.04))
            .text_size(px(typography::TOOLBAR_TITLE))
            .text_color(p.secondary)
            .children(face)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.foreground)
                    .child(author.name.clone()),
            )
            .children(author.bot.then(|| {
                div()
                    .px_1()
                    .rounded_full()
                    .border_1()
                    .border_color(p.border)
                    .text_size(px(typography::METADATA))
                    .child("Bot")
            }))
            .child(author.note.clone())
    });
    let content = body.nodes.get(block).map(|node| painter.node(node));
    let notice = (last && body.needs_github).then(|| {
        div()
            .pt_4()
            .text_size(px(typography::METADATA))
            .text_color(p.secondary)
            .child("Math and diagrams can be viewed on GitHub.")
    });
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
            .into_any_element();
    }
    div()
        .px_4()
        .when(last, |view| view.pb_3())
        .child(
            div()
                .w_full()
                .bg(p.card)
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
                        .children(notice),
                ),
        )
        .into_any_element()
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
