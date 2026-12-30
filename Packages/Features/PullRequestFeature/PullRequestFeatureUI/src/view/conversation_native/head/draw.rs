//! How the header looks, after `App/Resources/PRConversation.html`.

use super::super::{ConversationView, render::Painter};
use super::{ACTION, COPY, Parts, Status, Tile};
use gh_design_system::{Palette, column, icon, radius, row, typography};
use gpui::{
    AnyElement, Background, Div, MouseButton, Rgba, Role, Stateful, Window, canvas, div,
    pattern_slash, prelude::*, px, rgb, white,
};
use serde_json::Value;

/// The pill of a state: its colour and symbol, the one of the page of macOS.
fn state(name: &str) -> (Rgba, &'static str) {
    match name {
        "MERGED" => (rgb(0x8250df), "octicon:arrow.triangle.merge"),
        "CLOSED" => (rgb(0xcf222e), "octicon:xmark.circle"),
        "DRAFT" => (rgb(0x59636e), "octicon:arrow.triangle.pull"),
        _ => (rgb(0x1f883d), "octicon:arrow.triangle.pull"),
    }
}

/// The symbol that the core names for a merge status.
fn symbol(name: &str) -> &'static str {
    match name {
        "ready" => "checkmark.circle",
        "blocked" => "exclamationmark.circle",
        "conflicts" => "exclamationmark.triangle",
        "draft" => "circle.dashed",
        "merged" => "arrow.triangle.merge",
        "closed" => "xmark.circle",
        _ => "clock",
    }
}

fn tone(value: &Value, p: Palette) -> Rgba {
    match value.as_str().unwrap_or_default() {
        "success" => p.success,
        "warning" => p.warning,
        "danger" => p.danger,
        "accent" => p.accent,
        _ => p.secondary,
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

fn card(painter: &mut Painter<'_, '_>, parts: &Parts, status: &Status, p: Palette) -> Div {
    let value = &parts.head.status;
    let tint = tone(&value["tint"], p);
    let badge = div()
        .flex()
        .flex_none()
        .size_8()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(tint.opacity(0.14))
        .child(icon(symbol(value["symbol"].as_str().unwrap_or_default()), tint).points(20));
    let title = div()
        .text_size(px(15.))
        .line_height(px(20.))
        .child(painter.text(status.title, Some(2), false));
    painter.color = p.secondary;
    let reason = div()
        .text_size(px(typography::TOOLBAR_TITLE))
        .line_height(px(18.))
        .child(painter.text(status.reason, None, false));
    painter.color = p.foreground;
    let top = row().w_full().gap_3().px_4().py_3().child(badge).child(
        column()
            .flex_1()
            .min_w_0()
            .gap_0()
            .child(title)
            .child(reason),
    );
    let action = &value["action"];
    let top = top.children(
        status
            .action
            .map(|text| action_buttons(painter, status, text, action, p)),
    );
    let tiles: Vec<_> = status
        .tiles
        .iter()
        .enumerate()
        .map(|(index, parts)| tile(painter, parts, &value["tiles"][index], p))
        .collect();
    column()
        .w_full()
        .min_w_0()
        .gap_0()
        .overflow_hidden()
        .relative()
        .rounded(px(12.))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .child(measure(painter))
        .child(top)
        // Each tile draws its own top and left edge. The card hides the outer
        // ones. It does not clip to its corners, so the band rounds its own.
        .child(
            div()
                .rounded_b(px(11.))
                .bg(p.rail)
                .child(div().flex().flex_wrap().ml(px(-1.)).children(tiles)),
        )
}

fn tile(painter: &mut Painter<'_, '_>, parts: &Tile, value: &Value, p: Palette) -> Stateful<Div> {
    let card = painter.card;
    let link = painter.body.texts[parts.title].links.first();
    let link = link.map(|(_, url)| url.clone());
    let title = painter.text(parts.title, None, false);
    painter.color = p.secondary;
    let text = painter.text(parts.text, None, false);
    let text = (text, painter.view.wide_status);
    let note = parts.note.map(|note| painter.text(note, None, false));
    painter.color = p.foreground;
    let word = |key: &str| value[key].as_str().unwrap_or_default();
    let mut spoken = format!("{}: {}", word("title"), word("detail"));
    if !word("note").is_empty() {
        spoken = format!("{spoken}. {}", word("note"));
    }
    let view = div()
        .id(("conversation-tile", parts.title))
        .role(Role::Group)
        .aria_label(spoken)
        .flex_1()
        .min_w(px(170.))
        .px_4()
        .py_3()
        .border_t_1()
        .border_l_1()
        .border_color(p.border)
        .text_size(px(typography::METADATA))
        .child(
            row()
                .gap_1()
                .text_size(px(typography::TOOLBAR_TITLE))
                .child(match text {
                    // A wide card has the count beside the name.
                    (text, true) => row()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_baseline()
                        .gap_x_1p5()
                        .child(title)
                        .child(div().text_size(px(typography::METADATA)).child(text)),
                    (text, false) => column()
                        .gap_0()
                        .flex_1()
                        .min_w_0()
                        .child(title)
                        .child(div().text_size(px(typography::METADATA)).child(text)),
                })
                .children(
                    link.is_some()
                        .then(|| icon("chevron.right", p.secondary).points(12)),
                ),
        )
        .child(bar(value, p))
        .children(note.map(|note| div().pt_1().child(note)));
    let Some(url) = link else {
        return view;
    };
    let open = painter
        .cx
        .listener(move |view: &mut ConversationView, _, _: &mut Window, cx| {
            // A drag across the tile selects its text.
            if view.selected_text().is_none() {
                view.follow(card, &url, cx);
            }
        });
    view.cursor_pointer()
        .hover(move |style| style.bg(p.foreground.opacity(0.08)))
        .on_click(open)
}

/// The one action of the card, and beside a merge the button of its methods.
/// Their texts draw nothing: they are the Tab stops.
fn action_buttons(
    painter: &mut Painter<'_, '_>,
    status: &Status,
    text: usize,
    action: &Value,
    p: Palette,
) -> Div {
    let card = painter.card;
    let primary = action["primary"] == true;
    let enabled = action["enabled"] == true;
    let url = painter.body.texts[text].links[0].1.clone();
    let title = url.strip_prefix(ACTION).unwrap_or_default().to_owned();
    let click = painter
        .cx
        .listener(move |view: &mut ConversationView, _, _: &mut Window, cx| {
            view.follow(card, &url, cx)
        });
    let main = card_button(painter, text, primary, enabled, p)
        .aria_label(title.clone())
        .px_3()
        .rounded(px(radius::CONTROL))
        .when(status.methods.is_some(), |view| view.rounded_r_none())
        .when(enabled, |view| view.on_click(click))
        .child(title);
    let methods = status.methods.map(|text| {
        let idle = action["idle"] == true;
        let open = painter.cx.listener(
            move |view: &mut ConversationView, _, window: &mut Window, cx| {
                view.open_methods(card, window, cx)
            },
        );
        let place = status.anchor.clone();
        let measure = canvas(move |bounds, _, _| place.set(bounds), |_, _, _, _| {});
        let mark = if primary {
            white().into()
        } else {
            p.foreground
        };
        card_button(painter, text, primary, idle, p)
            .aria_label("Choose merge method")
            .relative()
            .w(px(28.))
            .justify_center()
            .rounded_r(px(radius::CONTROL))
            .when(idle, |view| view.on_click(open))
            .child(measure.absolute().size_full())
            .child(icon("chevron.down", mark).points(12))
    });
    row().flex_none().gap(px(1.)).child(main).children(methods)
}

/// The box of a button of the card, as the page of macOS draws it.
fn card_button(
    painter: &mut Painter<'_, '_>,
    text: usize,
    primary: bool,
    enabled: bool,
    p: Palette,
) -> Stateful<Div> {
    let focused = painter.view.keyboard == Some((painter.card, text, 0));
    let fill: Rgba = rgb(0x3b2f88);
    div()
        .id(("conversation-action", text))
        .role(Role::Button)
        .flex()
        .flex_none()
        .items_center()
        .h(px(28.))
        .border_1()
        .border_color(match (focused, primary) {
            (true, _) => p.accent,
            (false, true) => fill,
            (false, false) => p.border,
        })
        .text_size(px(typography::TOOLBAR_TITLE))
        .font_weight(gpui::FontWeight::MEDIUM)
        .when(primary, |view| view.bg(fill).text_color(white()))
        .when(!enabled, |view| view.opacity(0.45))
        .when(enabled, |view| view.cursor_pointer())
        .when(enabled && !primary, |view| {
            view.hover(move |style| style.bg(p.foreground.opacity(0.08)))
        })
        // A press on a button starts no selection.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Notes whether the card is at least 660 points wide, and draws again when
/// that changes.
fn measure(painter: &mut Painter<'_, '_>) -> impl IntoElement {
    let view = painter.cx.entity();
    canvas(
        move |bounds, _, cx| {
            let wide = bounds.size.width >= px(660.);
            if view.read(cx).wide_status != wide {
                let view = view.clone();
                cx.defer(move |cx| {
                    view.update(cx, |view, cx| {
                        view.wide_status = wide;
                        cx.notify();
                    });
                });
            }
        },
        |_, _, _, _| (),
    )
    .absolute()
    .size_full()
}

/// One part for each result, as wide as its count. A striped part stands for
/// what is not loaded, or for a tile without any result.
fn bar(value: &Value, p: Palette) -> Div {
    let part = |count: f32, fill: Background| {
        let mut part = div().h_full().min_w_0().flex_basis(px(0.)).bg(fill);
        part.style().flex_grow = Some(count);
        part
    };
    let segments = value["segments"].as_array();
    let mut parts: Vec<_> = segments
        .into_iter()
        .flatten()
        .map(|segment| {
            let count = segment["count"].as_u64().unwrap_or(1) as f32;
            part(count, tone(&segment["tint"], p).into())
        })
        .collect();
    if parts.is_empty() || value["more"] == true {
        let rest = tone(&value["rest"], p).opacity(0.5);
        parts.push(part(1., pattern_slash(rest, 2., 3.)));
    }
    // The bar does not clip to its corners, so its outer parts round their own.
    let mut parts = parts.into_iter();
    let first = parts.next().map(|part| part.rounded_l(px(4.)));
    let mut parts: Vec<_> = first.into_iter().chain(parts).collect();
    if let Some(last) = parts.pop() {
        parts.push(last.rounded_r(px(4.)));
    }
    row()
        .mt_2()
        .w_full()
        .h_2()
        .gap(px(2.))
        .overflow_hidden()
        .children(parts)
}
