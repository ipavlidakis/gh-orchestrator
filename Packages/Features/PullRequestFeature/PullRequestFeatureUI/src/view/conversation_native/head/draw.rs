//! How the header looks, after `App/Resources/PRConversation.html`.

use super::super::{ConversationView, render::Painter};
use super::{COPY, Parts, status::card};
use gh_design_system::{column, icon, radius, row, typography};
use gpui::{AnyElement, Div, Rgba, Role, Stateful, Window, div, prelude::*, px, rgb, white};

/// The pill of a state: its colour and symbol, the one of the page of macOS.
fn state(name: &str) -> (Rgba, &'static str) {
    match name {
        "MERGED" => (rgb(0x8250df), "octicon:arrow.triangle.merge"),
        "CLOSED" => (rgb(0xcf222e), "octicon:xmark.circle"),
        "DRAFT" => (rgb(0x59636e), "octicon:arrow.triangle.pull"),
        _ => (rgb(0x1f883d), "octicon:arrow.triangle.pull"),
    }
}

pub(in super::super) fn draw(mut painter: Painter<'_, '_>, parts: &Parts) -> AnyElement {
    let p = painter.p;
    let title = div()
        .text_size(px(24.))
        .line_height(px(31.))
        .child(painter.text(parts.title, Some(1), false));
    let title = match parts.rename {
        Some(text) => row()
            .items_start()
            .gap_2()
            // As on the page of macOS, the pencil follows the title.
            .child(title.min_w_0())
            .child(rename_button(&mut painter, text))
            .into_any_element(),
        None => title.into_any_element(),
    };
    let line = subtitle(&mut painter, parts);
    let card = parts
        .status
        .as_ref()
        .map(|status| card(&mut painter, parts, status, p));
    column()
        .w_full()
        .min_w_0()
        .gap_3()
        .pt_3()
        .pb_6()
        .child(title)
        .child(div().when(card.is_some(), |view| view.pb_3()).child(line))
        .children(card)
        .into_any_element()
}

fn subtitle(painter: &mut Painter<'_, '_>, parts: &Parts) -> Div {
    let p = painter.p;
    let (color, mark) = state(&parts.head.line.state);
    let pill = row()
        .flex_none()
        .h(px(26.))
        .gap_1()
        .px_3()
        .rounded_full()
        .bg(color)
        .text_color(white())
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(icon(mark, white().into()))
        .child(parts.head.line.label());
    painter.color = p.secondary;
    let words =
        |painter: &Painter<'_, '_>, index| div().min_w_0().child(painter.text(index, None, true));
    let line = words(painter, parts.line);
    let from = words(painter, parts.from);
    let time = parts.time.map(|time| words(painter, time));
    painter.color = p.link;
    let chip = |painter: &mut Painter<'_, '_>, index, copy| {
        let name = div()
            .min_w_0()
            .px_1p5()
            .rounded(px(radius::CONTROL))
            .bg(p.link.opacity(0.12))
            .line_height(px(20.))
            .text_size(px(typography::METADATA))
            .child(painter.text(index, None, true));
        row()
            .min_w_0()
            .max_w_full()
            .gap_1()
            .child(name)
            .child(copy_button(painter, copy))
    };
    let base = chip(painter, parts.base, parts.copy_base);
    let branch = chip(painter, parts.branch, parts.copy_branch);
    painter.color = p.foreground;
    row()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .gap_2()
        .text_size(px(typography::SECTION_TITLE))
        .child(pill)
        .child(line)
        .child(base)
        .child(from)
        .child(branch)
        .children(time)
}

fn copy_button(painter: &mut Painter<'_, '_>, text: usize) -> Stateful<Div> {
    let name = painter.body.texts[text].links[0].1.strip_prefix(COPY);
    let label = format!("Copy branch name {}", name.unwrap_or_default());
    // The smaller square gives the glyph the size of the one on the page of macOS.
    let symbol = "octicon:square.on.square";
    icon_link(painter, "conversation-copy", text, symbol, label, 10)
}

fn rename_button(painter: &mut Painter<'_, '_>, text: usize) -> Stateful<Div> {
    let label = "Edit pull request title".to_owned();
    let symbol = "octicon:pencil";
    icon_link(painter, "conversation-rename", text, symbol, label, 16)
}

/// A symbol that stands for the empty link of `text`.
fn icon_link(
    painter: &mut Painter<'_, '_>,
    id: &'static str,
    text: usize,
    symbol: &'static str,
    label: String,
    points: u16,
) -> Stateful<Div> {
    let (card, p) = (painter.card, painter.p);
    let url = painter.body.texts[text].links[0].1.clone();
    let focused = painter.view.keyboard == Some((card, text, 0));
    let click = painter
        .cx
        .listener(move |view: &mut ConversationView, _, _: &mut Window, cx| {
            view.follow(card, &url, cx)
        });
    div()
        .id((id, text))
        .role(Role::Button)
        .aria_label(label)
        .flex()
        .flex_none()
        .size(px(22.))
        .items_center()
        .justify_center()
        .rounded(px(radius::BUTTON))
        .border_1()
        .border_color(if focused {
            p.accent
        } else {
            gpui::transparent_black().into()
        })
        .cursor_pointer()
        .hover(move |style| style.bg(p.foreground.opacity(0.08)))
        .on_click(click)
        .child(icon(symbol, p.secondary).points(points))
}
