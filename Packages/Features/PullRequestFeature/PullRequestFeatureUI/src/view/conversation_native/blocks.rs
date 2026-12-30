//! Lists, tables and `details`, with the structure that assistive technology
//! gets for them.

use super::{
    model::{Cell, Item, Node, Piece},
    render::{Painter, SIZE, aligned, key},
};
use gh_design_system::{column, disclosure, radius};
use gpui::{
    AnyElement, Div, ElementId, FontWeight, MouseButton, Stateful, accesskit, div, prelude::*, px,
};

/// Text that is wider than this wraps inside its table cell.
const CELL_WIDTH: f32 = 360.;
const LINE: f32 = 21.;

impl Painter<'_, '_> {
    /// An element with a role for assistive technology. The id is stable
    /// because a text index names it.
    fn role(&self, name: &'static str, index: usize, role: accesskit::Role) -> Stateful<Div> {
        let id = ElementId::NamedInteger(name.into(), key(self.card, index));
        div().id(id).role(role)
    }

    pub(super) fn list(&mut self, items: &[Item]) -> AnyElement {
        let first = items.iter().find_map(|item| first_text(&item.content));
        let count = items.len();
        self.depth += 1;
        let rows: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(position, item)| self.item(item, position, count))
            .collect();
        self.depth -= 1;
        self.role(
            "conversation-list",
            first.unwrap_or(0),
            accesskit::Role::List,
        )
        .flex()
        .flex_col()
        .w_full()
        .gap_1()
        .children(rows)
        .into_any_element()
    }

    fn item(&mut self, item: &Item, position: usize, count: usize) -> AnyElement {
        let index = first_text(&item.content).unwrap_or(position);
        let marker = div()
            .flex_none()
            .w(px(if item.marker == "•" || item.task.is_some() {
                16.
            } else {
                22.
            }))
            .h(px(LINE))
            .flex()
            .items_center();
        let marker = match item.task {
            // Read only: task toggles are not a part of this proof.
            Some(checked) => {
                let label = self.body.texts.get(index).map(|text| text.text.clone());
                let p = self.p;
                let box_ = div()
                    .size(px(13.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if checked { p.accent } else { p.secondary })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |view| {
                        view.bg(p.accent)
                            .text_color(p.card)
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .child("✓")
                    });
                self.role("conversation-task", index, accesskit::Role::CheckBox)
                    .aria_toggled(if checked {
                        accesskit::Toggled::True
                    } else {
                        accesskit::Toggled::False
                    })
                    .aria_label(label.unwrap_or_default())
                    .flex()
                    .items_center()
                    .h(px(LINE))
                    .w(px(16.))
                    .flex_none()
                    .child(box_)
                    .into_any_element()
            }
            None if item.marker == "•" => {
                let color = self.color;
                let dot = div().size(px(6.));
                let dot = match self.depth {
                    1 => dot.rounded_full().bg(color),
                    2 => dot.rounded_full().border_1().border_color(color),
                    _ => dot.bg(color),
                };
                marker.child(dot).into_any_element()
            }
            None => marker
                .text_size(px(SIZE))
                .line_height(px(LINE))
                .text_color(self.color)
                .child(item.marker.clone())
                .into_any_element(),
        };
        let content = self.stack(&item.content).flex_1().gap_1();
        self.role("conversation-item", index, accesskit::Role::ListItem)
            .aria_position_in_set(position + 1)
            .aria_size_of_set(count)
            .flex()
            .items_start()
            .gap_2()
            .child(marker)
            .child(content)
            .into_any_element()
    }

    /// Columns take the width of their content. A table that is wider than
    /// the card scrolls sideways.
    pub(super) fn table(&mut self, rows: &[Vec<Cell>]) -> AnyElement {
        let p = self.p;
        let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let id = rows
            .iter()
            .flatten()
            .find_map(|cell| first_text(&cell.content))
            .unwrap_or(0);
        let mut cells = Vec::with_capacity(rows.len() * columns);
        for (row, line) in rows.iter().enumerate() {
            for column in 0..columns {
                let cell = line.get(column);
                let header = cell.is_some_and(|cell| cell.header);
                let content = cell.map(|cell| {
                    aligned(cell.align)
                        .w_full()
                        .child(self.stack(&cell.content).gap_1())
                });
                let role = if header {
                    accesskit::Role::ColumnHeader
                } else {
                    accesskit::Role::Cell
                };
                cells.push(
                    self.role("conversation-cell", id << 8 | cells.len(), role)
                        .aria_row_index(row)
                        .aria_column_index(column)
                        .max_w(px(CELL_WIDTH))
                        .px_3()
                        .py_1()
                        .when(row > 0, |view| view.border_t_1().border_color(p.border))
                        .when(column > 0, |view| view.border_l_1().border_color(p.border))
                        .when(row % 2 == 1, |view| view.bg(p.foreground.opacity(0.04)))
                        .when(header, |view| view.font_weight(FontWeight::SEMIBOLD))
                        .children(content),
                );
            }
        }
        let grid = self
            .role("conversation-table", id, accesskit::Role::Table)
            .aria_row_count(rows.len())
            .aria_column_count(columns)
            .flex_none()
            .grid()
            .grid_cols_max_content(u16::try_from(columns).unwrap_or(u16::MAX))
            .border_1()
            .border_color(p.border)
            .rounded(px(radius::CONTROL))
            .children(cells);
        div()
            .id(ElementId::NamedInteger(
                "conversation-table-scroll".into(),
                key(self.card, id),
            ))
            .w_full()
            .flex()
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .child(grid)
            .into_any_element()
    }

    pub(super) fn details(
        &mut self,
        id: usize,
        open: bool,
        summary: usize,
        content: &[Node],
    ) -> AnyElement {
        let open = self.view.is_open(self.card, id, open);
        let card = self.card;
        let view = self.cx.entity();
        let toggle = disclosure(
            ElementId::NamedInteger("conversation-details".into(), key(card, id)),
            self.body.texts[summary].text.clone(),
            open,
            true,
            // Tab is the view's own, in reading order.
            false,
            self.p,
            move |_, cx| view.update(cx, |view, cx| view.toggle(card, id, cx)),
        );
        let head = div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div()
                    .pt(px(4.))
                    // A press on the control starts no selection.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(toggle),
            )
            .child(div().flex_1().min_w_0().child({
                let mut title = self.text(summary, None, false);
                title.expanded = Some(open);
                title
            }));
        column()
            .w_full()
            .gap_2()
            .text_size(px(SIZE))
            .line_height(px(LINE))
            .child(head)
            .when(open, |view| view.child(self.stack(content).pl_5()))
            .into_any_element()
    }
}

fn first_text(nodes: &[Node]) -> Option<usize> {
    nodes.iter().find_map(|node| match node {
        Node::Text(index, ..) | Node::Code(index) | Node::Snippet(index, _) => Some(*index),
        Node::Quote(content) | Node::Alert(_, content) => first_text(content),
        Node::List(items) => items.iter().find_map(|item| first_text(&item.content)),
        Node::Table { rows, .. } => rows
            .iter()
            .flatten()
            .find_map(|cell| first_text(&cell.content)),
        Node::Details { summary, .. } => Some(*summary),
        Node::Flow(pieces, _) => pieces.first().map(|piece| match piece {
            Piece::Text(index) | Piece::Image(index) => *index,
        }),
        Node::Rule => None,
    })
}
