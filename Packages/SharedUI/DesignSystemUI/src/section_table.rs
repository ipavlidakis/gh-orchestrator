use crate::{Palette, control, label, row};
use gpui::{App, Div, ElementId, FontWeight, Role, SharedString, Stateful, div, prelude::*, px};

/// A disclosure button with an item count. The caller owns the expanded content.
pub fn section_header(
    id: impl Into<ElementId>,
    title: SharedString,
    count: usize,
    expanded: bool,
    toggle: impl Fn(&mut App) + Clone + 'static,
    p: Palette,
) -> Stateful<Div> {
    control(id, "", p, toggle)
        .aria_label(format!("{title}, {count}"))
        .aria_expanded(expanded)
        .justify_start()
        .gap_2()
        .child(label(if expanded { "▾" } else { "▸" }, 13., p.secondary))
        .child(label(title, 13., p.foreground).font_weight(FontWeight::SEMIBOLD))
        .child(label(count.to_string(), 11., p.secondary))
}

/// A compact table with equal-width columns. Each data row has one cell per header.
pub fn table<const N: usize>(
    id: impl Into<ElementId>,
    headers: [SharedString; N],
    rows: impl IntoIterator<Item = [SharedString; N]>,
    p: Palette,
) -> Stateful<Div> {
    let table_row = |index, cells: [SharedString; N], header: bool| {
        row()
            .id(index)
            .role(Role::Row)
            .gap_0()
            .min_h(px(if header { 24. } else { 26. }))
            .when(header, |row| row.border_b_1().border_color(p.border))
            .when(!header && index % 2 == 0, |row| row.bg(p.background))
            .children(cells.into_iter().enumerate().map(|(index, text)| {
                label(text, 12., if header { p.secondary } else { p.foreground })
                    .id(index)
                    .role(if header {
                        Role::ColumnHeader
                    } else {
                        Role::Cell
                    })
                    .flex_1()
                    .min_w_0()
                    .px(px(10.))
                    .py_1()
                    .whitespace_normal()
                    .when(header, |cell| cell.font_weight(FontWeight::SEMIBOLD))
            }))
    };
    div()
        .id(id)
        .role(Role::Table)
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .overflow_hidden()
        .child(table_row(0usize, headers, true))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(index, cells)| table_row(index + 1, cells, false)),
        )
}
