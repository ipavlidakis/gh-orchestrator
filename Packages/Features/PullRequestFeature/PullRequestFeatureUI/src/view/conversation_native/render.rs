//! Draws the blocks of a body with the shared tokens.

use super::{
    ConversationView,
    model::{Body, Cell, Face, Item, Kind, Node, Text},
    text::Selectable,
};
use gh_design_system::{Palette, column, disclosure, radius, row, typography};
use gpui::{
    AnyElement, Context, Div, FontStyle, FontWeight, Hsla, Rgba, StrikethroughStyle, TextRun,
    UnderlineStyle, div, font, prelude::*, px, rgb,
};
use pull_request_feature_core::html::{AlertKind, Align, Change, Token};
use std::{ops::Range, rc::Rc};

pub(super) const SANS: &str = ".SystemUIFont";
const MONO: &str = ".AppleSystemUIFontMonospaced";
const SIZE: f32 = typography::SECTION_TITLE;

/// What one text looks like now.
pub(super) struct Marks {
    pub selected: Option<Range<usize>>,
    /// The link that the keyboard is on.
    pub focused: Option<Range<usize>>,
}

/// Splits a text where its look changes.
/// `block` is a code block, which has one background behind all of it.
pub(super) fn runs(
    text: &Text,
    marks: &Marks,
    p: Palette,
    dark: bool,
    block: bool,
) -> Vec<TextRun> {
    let mut cuts = vec![0, text.text.len()];
    cuts.extend(text.faces.iter().flat_map(|(r, _)| [r.start, r.end]));
    cuts.extend(text.links.iter().flat_map(|(r, _)| [r.start, r.end]));
    for range in [&marks.selected, &marks.focused].into_iter().flatten() {
        cuts.extend([range.start, range.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let pick = |light: u32, night: u32| rgb(if dark { night } else { light });
    cuts.windows(2)
        .map(|cut| {
            let (from, to) = (cut[0], cut[1]);
            let holds = |range: &Range<usize>| range.start <= from && from < range.end;
            let face = text
                .faces
                .iter()
                .find(|(range, _)| holds(range))
                .map_or_else(Face::default, |(_, face)| *face);
            let link = text.links.iter().any(|(range, _)| holds(range));
            let color: Rgba = match face.token {
                Some(Token::Comment) => p.secondary,
                Some(Token::Keyword) => p.danger,
                Some(Token::String) => pick(0x0969da, 0x58a6ff),
                Some(Token::Constant) => pick(0x8250df, 0xd2a8ff),
                None if link => p.accent,
                None if face.placeholder => p.secondary,
                None => p.foreground,
            };
            let background: Option<Hsla> = if marks.selected.as_ref().is_some_and(holds) {
                Some(pick(0xb4d5fe, 0x264f78).into())
            } else if marks.focused.as_ref().is_some_and(holds) {
                Some(p.accent.opacity(0.25).into())
            } else {
                match face.change {
                    Some(Change::Added) => Some(p.success.opacity(0.14).into()),
                    Some(Change::Removed) => Some(p.danger.opacity(0.14).into()),
                    Some(Change::Context) => None,
                    None if (face.code && !block) || face.placeholder => {
                        Some(p.foreground.opacity(0.07).into())
                    }
                    None => None,
                }
            };
            let mut font = font(if face.code { MONO } else { SANS });
            if face.bold {
                font.weight = FontWeight::SEMIBOLD;
            }
            if face.italic || face.placeholder {
                font.style = FontStyle::Italic;
            }
            TextRun {
                len: to - from,
                font,
                color: color.into(),
                background_color: background,
                underline: (link || face.underline).then(|| UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                strikethrough: face.strike.then(|| StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
            }
        })
        .collect()
}

pub(super) struct Painter<'a, 'b> {
    pub view: &'a ConversationView,
    pub card: usize,
    pub body: &'a Body,
    pub p: Palette,
    pub dark: bool,
    pub cx: &'a mut Context<'b, ConversationView>,
}

impl Painter<'_, '_> {
    fn text(&self, index: usize, heading: Option<u8>, block: bool) -> Selectable {
        let text = &self.body.texts[index];
        let marks = self.view.marks(self.card, index, text.text.len());
        let runs = runs(text, &marks, self.p, self.dark, block);
        let mut element = Selectable::new(
            self.card,
            index,
            &text.text,
            runs,
            self.view.registry.clone(),
        );
        element.links = text.links.iter().map(|(range, _)| range.clone()).collect();
        element.heading = heading;
        if !text.links.is_empty() {
            let (view, card) = (self.cx.weak_entity(), self.card);
            element.press = Some(Rc::new(move |link, cx| {
                view.update(cx, |view, cx| {
                    let url = view.bodies[card].texts[index].links[link].1.clone();
                    view.follow(card, &url, cx);
                })
                .ok();
            }));
        }
        element
    }

    pub fn nodes(&mut self, nodes: &[Node]) -> Vec<AnyElement> {
        nodes.iter().map(|node| self.node(node)).collect()
    }

    fn stack(&mut self, nodes: &[Node]) -> Div {
        column()
            .w_full()
            .min_w_0()
            .gap_3()
            .children(self.nodes(nodes))
    }

    fn scrolling(&self, index: usize) -> gpui::Stateful<Div> {
        div()
            .id(("conversation-code", self.card << 20 | index))
            .w_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .rounded(px(radius::BUTTON))
            .bg(self.p.foreground.opacity(0.05))
            .p_3()
            .text_size(px(typography::BODY))
            .line_height(px(19.))
            .whitespace_nowrap()
    }

    fn node(&mut self, node: &Node) -> AnyElement {
        let p = self.p;
        match node {
            Node::Text(index, kind, align) => {
                let (size, heading) = match kind {
                    Kind::Paragraph => (SIZE, None),
                    Kind::Heading(level) => (
                        match level {
                            1 => 22.,
                            2 => 19.,
                            3 => 16.,
                            _ => SIZE,
                        },
                        Some(*level),
                    ),
                };
                aligned(*align)
                    .text_size(px(size))
                    .line_height(px((size * 1.5).round()))
                    .child(self.text(*index, heading, false))
                    .into_any_element()
            }
            Node::Code(index) => self
                .scrolling(*index)
                .child(div().flex_none().child(self.text(*index, None, true)))
                .into_any_element(),
            Node::Snippet(index, numbers) => {
                let gutter = numbers.iter().any(Option::is_some).then(|| {
                    column()
                        .gap_0()
                        .items_end()
                        .pr_3()
                        .text_color(p.secondary)
                        .children(numbers.iter().map(|number| {
                            div().child(number.map_or_else(String::new, |n| n.to_string()))
                        }))
                });
                self.scrolling(*index)
                    .flex()
                    .font_family(MONO)
                    .children(gutter)
                    .child(div().flex_none().child(self.text(*index, None, true)))
                    .into_any_element()
            }
            Node::Quote(content) => self
                .stack(content)
                .pl_3()
                .border_l_2()
                .border_color(p.border)
                .text_color(p.secondary)
                .into_any_element(),
            Node::Alert(kind, content) => {
                let tint = match kind {
                    AlertKind::Note => p.accent,
                    AlertKind::Tip => p.success,
                    AlertKind::Important => p.accent,
                    AlertKind::Warning => p.warning,
                    AlertKind::Caution => p.danger,
                };
                self.stack(content)
                    .gap_1()
                    .pl_3()
                    .py_1()
                    .border_l_2()
                    .border_color(tint)
                    .into_any_element()
            }
            Node::List(items) => column()
                .w_full()
                .gap_1()
                .children(items.iter().map(|item| self.item(item)).collect::<Vec<_>>())
                .into_any_element(),
            Node::Table { rows, weights } => column()
                .w_full()
                .gap_0()
                .border_1()
                .border_color(p.border)
                .rounded(px(radius::CONTROL))
                .children(
                    rows.iter()
                        .enumerate()
                        .map(|(index, cells)| self.row(index, cells, weights))
                        .collect::<Vec<_>>(),
                )
                .into_any_element(),
            Node::Details {
                id,
                open,
                summary,
                content,
            } => {
                let open = self.view.is_open(self.card, *id, *open);
                let (card, id) = (self.card, *id);
                let view = self.cx.entity();
                let title = self.body.texts[*summary].text.clone();
                let toggle = disclosure(
                    ("conversation-details", card << 20 | id),
                    title,
                    open,
                    true,
                    p,
                    move |_, cx| view.update(cx, |view, cx| view.toggle(card, id, cx)),
                );
                let head = div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(div().pt(px(4.)).child(toggle))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.text(*summary, None, false)),
                    );
                column()
                    .w_full()
                    .gap_2()
                    .text_size(px(SIZE))
                    .line_height(px(21.))
                    .child(head)
                    .when(open, |view| view.child(self.stack(content).pl_5()))
                    .into_any_element()
            }
            Node::Rule => div().h(px(1.)).w_full().bg(p.border).into_any_element(),
        }
    }

    fn item(&mut self, item: &Item) -> Div {
        let marker = match item.task {
            // Read only: task toggles are not a part of this proof.
            Some(true) => "☑".into(),
            Some(false) => "☐".into(),
            None => item.marker.clone(),
        };
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .flex_none()
                    .min_w(px(18.))
                    .text_size(px(SIZE))
                    .line_height(px(21.))
                    .child(marker),
            )
            .child(self.stack(&item.content).flex_1().gap_1())
    }

    fn row(&mut self, index: usize, cells: &[Cell], weights: &[f32]) -> Div {
        let p = self.p;
        let total: f32 = weights.iter().sum();
        row()
            .w_full()
            .items_stretch()
            .gap_0()
            .when(index > 0, |row| row.border_t_1().border_color(p.border))
            .when(index % 2 == 1, |row| row.bg(p.foreground.opacity(0.04)))
            .children(
                cells
                    .iter()
                    .enumerate()
                    .map(|(column, cell)| {
                        let share = weights.get(column).copied().unwrap_or(4.) / total.max(1.);
                        aligned(cell.align)
                            .w(gpui::relative(share))
                            .min_w_0()
                            .px_2()
                            .py_1()
                            .when(cell.header, |view| view.font_weight(FontWeight::SEMIBOLD))
                            .child(self.stack(&cell.content).gap_1())
                    })
                    .collect::<Vec<_>>(),
            )
    }
}

fn aligned(align: Option<Align>) -> Div {
    let view = div().w_full().min_w_0();
    match align {
        Some(Align::Center) => view.text_center(),
        Some(Align::Right) => view.text_right(),
        Some(Align::Left) | None => view,
    }
}

/// The header and the body of one comment.
pub(super) fn card(mut painter: Painter<'_, '_>, author: &str) -> AnyElement {
    let p = painter.p;
    let notice = painter.body.needs_github.then(|| {
        div()
            .text_size(px(typography::METADATA))
            .text_color(p.secondary)
            .child("Math and diagrams can be viewed on GitHub.")
    });
    let body = &painter.body.nodes;
    let content = painter.stack(body).p_4().children(notice);
    div()
        .px_4()
        .pb_3()
        .child(
            column()
                .w_full()
                .gap_0()
                .rounded(px(radius::CONTROL))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    div()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(p.border)
                        .text_size(px(typography::TOOLBAR_TITLE))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(author.to_owned()),
                )
                .child(content),
        )
        .into_any_element()
}
