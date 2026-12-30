//! Draws the blocks of a body with the shared tokens.

use super::{
    ConversationView,
    model::{Body, Face, Kind, Node, Text},
    text::Selectable,
};
use gh_design_system::{Palette, column, family, typography};
use gpui::{
    AnyElement, Context, Div, FontStyle, FontWeight, Hsla, Rgba, StrikethroughStyle, TextRun,
    UnderlineStyle, div, font, prelude::*, px, rgb,
};
use pull_request_feature_core::html::{AlertKind, Align, Change, Token};
use std::{ops::Range, rc::Rc};

pub(super) const SIZE: f32 = typography::SECTION_TITLE;

/// What one text looks like now.
pub(super) struct Marks {
    pub selected: Option<Range<usize>>,
    /// The link that the keyboard is on.
    pub focused: Option<Range<usize>>,
}

/// Splits a text where its look changes.
pub(super) fn runs(
    text: &Text,
    marks: &Marks,
    p: Palette,
    dark: bool,
    plain: Rgba,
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
            // Faces and links are in order, so a long text stays linear.
            let face_at = text.faces.partition_point(|(range, _)| range.end <= from);
            let link_at = text.links.partition_point(|(range, _)| range.end <= from);
            let face = text
                .faces
                .get(face_at)
                .filter(|(range, _)| holds(range))
                .map_or_else(Face::default, |(_, face)| *face);
            let link = text
                .links
                .get(link_at)
                .is_some_and(|(range, _)| holds(range))
                && !face.quiet;
            let color: Rgba = match face.token {
                Some(Token::Comment) => p.secondary,
                Some(Token::Keyword) => p.danger,
                Some(Token::String) => pick(0x0969da, 0x58a6ff),
                Some(Token::Constant) => pick(0x8250df, 0xd2a8ff),
                None if link => p.link,
                None if face.strong => p.foreground,
                None if face.muted => p.secondary,
                None if face.placeholder => p.secondary,
                None => plain,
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
                    None if face.placeholder => Some(p.code.into()),
                    None => None,
                }
            };
            let mut font = font(if face.code {
                family::monospace()
            } else {
                family::sans()
            });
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
    /// The colour of plain text in the block that is being drawn.
    pub color: Rgba,
    /// How many lists surround the block.
    pub depth: usize,
    pub cx: &'a mut Context<'b, ConversationView>,
}

impl Painter<'_, '_> {
    /// The text size. A thread in a card of Files changed or Comments is as
    /// small as on macOS.
    pub(super) fn size(&self) -> f32 {
        if self.view.flow {
            typography::TOOLBAR_TITLE
        } else {
            SIZE
        }
    }

    /// `block` is a code block, which has one background behind all of it.
    pub(super) fn text(&self, index: usize, heading: Option<u8>, block: bool) -> Selectable {
        let text = &self.body.texts[index];
        let marks = self.view.marks(self.card, index, &text.text);
        let runs = runs(text, &marks, self.p, self.dark, self.color);
        let mut element = Selectable::new(
            self.card,
            index,
            &text.text,
            runs,
            self.view.registry.clone(),
        );
        element.links = text.links.iter().map(|(range, _)| range.clone()).collect();
        if !block {
            // A link that looks as the text around it has no chip.
            let code = text.faces.iter().filter(|(_, f)| f.code && !f.quiet);
            element.chips = code.map(|(range, _)| range.clone()).collect();
            element.chip = self.p.code.into();
        }
        element.heading = heading;
        if let Some((card, at, byte)) = self.view.reveal
            && (card, at) == (self.card, index)
        {
            let view = self.cx.weak_entity();
            let show = Rc::new(move |top, cx: &mut gpui::App| {
                view.update(cx, |view, cx| view.show_target(top, cx)).ok();
            });
            element.reveal = Some((byte, show));
        }
        if !text.links.is_empty() {
            let (view, card) = (self.cx.weak_entity(), self.card);
            element.press = Some(Rc::new(move |link, cx| {
                view.update(cx, |view, cx| {
                    if let Some(url) = view.url((card, index, link)) {
                        view.follow(card, &url, cx);
                    }
                })
                .ok();
            }));
        }
        element
    }

    pub fn nodes(&mut self, nodes: &[Node]) -> Vec<AnyElement> {
        nodes.iter().map(|node| self.node(node)).collect()
    }

    pub(super) fn stack(&mut self, nodes: &[Node]) -> Div {
        column()
            .w_full()
            .min_w_0()
            .gap_4()
            .children(self.nodes(nodes))
    }

    fn scrolling(&self, index: usize) -> gpui::Stateful<Div> {
        div()
            .id(gpui::ElementId::NamedInteger(
                "conversation-code".into(),
                key(self.card, index),
            ))
            .w_full()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .rounded(px(8.))
            .bg(self.p.code)
            .p_3()
            .text_size(px(typography::BODY))
            .line_height(px(19.))
            .whitespace_nowrap()
    }

    pub(super) fn node(&mut self, node: &Node) -> AnyElement {
        let p = self.p;
        match node {
            Node::Text(index, kind, align) => {
                let (size, line, heading) = match kind {
                    Kind::Paragraph => (self.size(), 1.5, None),
                    Kind::Heading(level) => (
                        match level {
                            1 => 24.,
                            2 => 20.,
                            3 => 17.,
                            _ => self.size(),
                        },
                        1.3,
                        Some(*level),
                    ),
                };
                // The margins of the page, less the gap of 16 between blocks:
                // 24 above and 12 below a large heading, 19 around a small one.
                let (above, below) = match heading {
                    Some(1..=3) => (8., -4.),
                    Some(_) => (3., 3.),
                    None => (0., 0.),
                };
                let first = self.body.starts.first().is_none_or(|start| index == start);
                let last = *index + 1 == self.body.texts.len();
                aligned(*align)
                    .w_full()
                    .when(!first, |view| view.pt(px(above)))
                    .when(!last, |view| view.mb(px(below)))
                    .text_size(px(size))
                    .line_height(px((size * line).round()))
                    .child(self.text(*index, heading, false))
                    .into_any_element()
            }
            Node::Flow(pieces, align) => self.flow(pieces, *align),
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
                    .font_family(family::monospace())
                    .children(gutter)
                    .child(div().flex_none().child(self.text(*index, None, true)))
                    .into_any_element()
            }
            Node::Quote(content) => {
                let outer = std::mem::replace(&mut self.color, p.secondary);
                let quote = self
                    .stack(content)
                    .px_4()
                    .border_l(px(3.))
                    .border_color(p.border);
                self.color = outer;
                quote.into_any_element()
            }
            Node::Alert(kind, content) => {
                // The accent stands for the purple of an important alert.
                let tint = match kind {
                    AlertKind::Note => p.link,
                    AlertKind::Important => p.accent,
                    AlertKind::Tip => p.success,
                    AlertKind::Warning => p.warning,
                    AlertKind::Caution => p.danger,
                };
                let mut children = Vec::with_capacity(content.len());
                for (index, node) in content.iter().enumerate() {
                    let outer = self.color;
                    if index == 0 {
                        self.color = tint;
                    }
                    children.push(self.node(node));
                    self.color = outer;
                }
                column()
                    .w_full()
                    .min_w_0()
                    // Each paragraph keeps its margin of 16, also the last.
                    .gap_4()
                    .px_4()
                    .pt_2()
                    .pb_6()
                    .border_l(px(3.))
                    .border_color(tint)
                    .children(children)
                    .into_any_element()
            }
            Node::List(items) => self.list(items),
            Node::Table { rows, .. } => self.table(rows),
            Node::Details {
                id,
                open,
                summary,
                content,
            } => self.details(*id, *open, *summary, content),
            Node::Rule => div()
                .w_full()
                .py_1()
                .child(div().h(px(1.)).w_full().bg(p.border))
                .into_any_element(),
        }
    }
}

/// The number in an element id. A card never reaches the bits of another.
pub(super) fn key(card: usize, index: usize) -> u64 {
    (card as u64) << 40 | index as u64
}

pub(super) fn aligned(align: Option<Align>) -> Div {
    let view = div().min_w_0();
    match align {
        Some(Align::Center) => view.text_center(),
        Some(Align::Right) => view.text_right(),
        Some(Align::Left) | None => view,
    }
}
