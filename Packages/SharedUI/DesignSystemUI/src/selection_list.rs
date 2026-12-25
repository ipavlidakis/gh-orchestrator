use crate::controls::control_in_window;
use crate::{Palette, ScrollIndicator, column, control, icon, label, row};
use gpui::{
    AccessibleAction, App, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, Role,
    ScrollStrategy, SharedString, Stateful, UniformListScrollHandle, Window, div, prelude::*, px,
    uniform_list,
};
use std::rc::Rc;

#[derive(Clone, PartialEq, Eq)]
pub struct ListItem {
    /// A unique, stable identity within this list. Labels may repeat.
    pub key: SharedString,
    pub label: SharedString,
    pub symbol: Option<&'static str>,
}

/// Shared single-selection state. Retain one entity per list.
/// Indices refer to the current item order. The list reveals keyboard selections.
pub struct ListSelection {
    items: Vec<ListItem>,
    selected: Option<usize>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    indicator: ScrollIndicator,
}

impl ListSelection {
    pub fn new(items: Vec<ListItem>, cx: &App) -> Self {
        Self {
            items,
            selected: None,
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            indicator: ScrollIndicator::default(),
        }
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn selected_item(&self) -> Option<&ListItem> {
        self.selected.and_then(|index| self.items.get(index))
    }

    /// Replace the data without replacing the list entity or its focus handle.
    /// Preserve the scroll offset and keep a surviving selection by key.
    /// Clear selection if its key disappears.
    pub fn replace_items(&mut self, items: Vec<ListItem>, cx: &mut Context<Self>) {
        if self.items == items {
            return;
        }
        self.selected = matching_index(&items, self.selected_item());
        self.items = items;
        cx.notify();
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.items.len() {
            self.selected = Some(index);
            self.reveal(index);
            cx.notify();
        }
    }

    pub fn reveal(&self, index: usize) {
        if index < self.items.len() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub fn append(&mut self, item: ListItem, cx: &mut Context<Self>) {
        self.items.push(item);
        self.select(self.items.len() - 1, cx);
    }

    /// Return the removed item to the owner and select its nearest surviving neighbor.
    pub fn remove_selected(&mut self, cx: &mut Context<Self>) -> Option<ListItem> {
        let index = self.selected.take()?;
        let removed = self.items.remove(index);
        if let Some(last) = self.items.len().checked_sub(1) {
            self.select(index.min(last), cx);
        } else {
            cx.notify();
        }
        Some(removed)
    }

    fn key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        if let Some(index) = adjacent(self.selected, self.items.len(), &key.key) {
            self.select(index, cx);
            cx.stop_propagation();
        }
    }
}

fn matching_index(items: &[ListItem], selected: Option<&ListItem>) -> Option<usize> {
    let key = &selected?.key;
    items.iter().position(|item| item.key == *key)
}

fn adjacent(selected: Option<usize>, len: usize, key: &str) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match key {
        "up" => Some(selected.map_or(last, |index| index.saturating_sub(1))),
        "down" => Some(selected.map_or(0, |index| (index + 1).min(last))),
        _ => None,
    }
}

/// A focusable, virtualized sidebar. Supply a bounded height in points.
pub fn sidebar_list(
    name: SharedString,
    selection: &Entity<ListSelection>,
    height: f32,
    p: Palette,
    cx: &App,
) -> Stateful<Div> {
    selection_list(name, selection, height, true, None, p, cx)
}

/// A virtualized list with a caller-provided Add action and a Remove action.
/// The Add action may open a picker or append a row to the supplied selection entity.
pub fn selectable_list(
    name: SharedString,
    selection: &Entity<ListSelection>,
    height: f32,
    add: impl Fn(&mut App) + Clone + 'static,
    on_remove: impl Fn(ListItem, &mut App) + Clone + 'static,
    p: Palette,
    cx: &App,
) -> Stateful<Div> {
    list_with_actions(name, selection, height, add, on_remove, None, p, cx)
}

/// A list whose removal action leaves the selected item in place while the owner confirms.
#[allow(clippy::too_many_arguments)]
pub fn confirming_list(
    name: SharedString,
    selection: &Entity<ListSelection>,
    height: f32,
    add: impl Fn(&mut App) + Clone + 'static,
    confirm: impl Fn(ListItem, &mut App) + Clone + 'static,
    menu: impl Fn(ListItem, &mut App) + 'static,
    p: Palette,
    cx: &App,
) -> Stateful<Div> {
    list_with_actions(
        name,
        selection,
        height,
        add,
        confirm.clone(),
        Some(ListActions {
            confirm: Rc::new(confirm),
            menu: Rc::new(menu),
        }),
        p,
        cx,
    )
}

type ItemAction = Rc<dyn Fn(ListItem, &mut App)>;

#[derive(Clone)]
struct ListActions {
    confirm: ItemAction,
    menu: ItemAction,
}

#[allow(clippy::too_many_arguments)]
fn list_with_actions(
    name: SharedString,
    selection: &Entity<ListSelection>,
    height: f32,
    add: impl Fn(&mut App) + Clone + 'static,
    on_remove: impl Fn(ListItem, &mut App) + Clone + 'static,
    actions: Option<ListActions>,
    p: Palette,
    cx: &App,
) -> Stateful<Div> {
    let remove = selection.clone();
    let confirming = actions.is_some();
    column()
        .id(name.clone())
        .gap_0()
        .rounded(px(8.))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .child(selection_list(
            name.clone(),
            selection,
            height,
            false,
            actions,
            p,
            cx,
        ))
        .child(
            row()
                .border_t_1()
                .border_color(p.border)
                .p_1()
                .child(control("add", "+", p, add).aria_label(format!("Add to {name}")))
                .child(match selection.read(cx).selected() {
                    Some(_) => control_in_window("remove", "−", p, move |window, cx| {
                        let item = if confirming {
                            remove.read(cx).selected_item().cloned()
                        } else {
                            remove.update(cx, |state, cx| {
                                let item = state.remove_selected(cx);
                                if state.is_empty() {
                                    window.focus(&state.focus, cx);
                                }
                                item
                            })
                        };
                        if let Some(item) = item {
                            let on_remove = on_remove.clone();
                            cx.defer(move |cx| on_remove(item, cx));
                        }
                    })
                    .aria_label(format!("Remove from {name}")),
                    None => label("−", 12., p.secondary.opacity(0.55))
                        .id("remove")
                        .role(Role::Button)
                        .aria_label(format!("Remove from {name}"))
                        .aria_description("Unavailable without a selection")
                        .px_2(),
                }),
        )
}

fn selection_list(
    name: SharedString,
    selection: &Entity<ListSelection>,
    height: f32,
    sidebar: bool,
    actions: Option<ListActions>,
    p: Palette,
    cx: &App,
) -> Stateful<Div> {
    let state = selection.read(cx);
    let list = selection.clone();
    let keys = selection.clone();
    let confirm = actions.as_ref().map(|actions| actions.confirm.clone());
    div()
        .id(name.clone())
        .role(Role::ListBox)
        .aria_label(name)
        .track_focus(&state.focus)
        .border_1()
        .border_color(p.foreground.opacity(0.))
        .focus(move |style| style.border_color(p.accent))
        .on_key_down(move |event, window, cx| {
            if event.keystroke.key == "backspace"
                && !event.keystroke.modifiers.modified()
                && keys.read(cx).is_focused(window)
                && let (Some(confirm), Some(item)) =
                    (&confirm, keys.read(cx).selected_item().cloned())
            {
                let confirm = confirm.clone();
                cx.stop_propagation();
                cx.defer(move |cx| confirm(item, cx));
                return;
            }
            keys.update(cx, |state, cx| state.key(event, cx));
        })
        .child(
            uniform_list("items", state.items.len(), move |range, _, cx| {
                let state = list.read(cx);
                range
                    .map(|index| {
                        item_row(
                            index,
                            &state.items[index],
                            state.selected == Some(index),
                            sidebar,
                            p,
                            &list,
                            actions.as_ref().map(|actions| actions.menu.clone()),
                        )
                    })
                    .collect()
            })
            .track_scroll(&state.scroll)
            .with_decoration(state.indicator.decoration(p.secondary.opacity(0.68)))
            .h(px(height)),
        )
}

/// Shared source-list geometry and selection treatment. Hierarchical callers
/// provide their own focus, disclosure and activation semantics.
pub fn sidebar_row<T: Styled + FluentBuilder>(row: T, selected: bool, p: Palette) -> T {
    row.w_full()
        .h(px(28.))
        .pl_2()
        .pr(px(10.))
        .rounded(px(6.))
        .when(selected, |row| {
            row.bg(p.accent.opacity(0.13))
                .font_weight(FontWeight::SEMIBOLD)
        })
}

fn item_row(
    index: usize,
    item: &ListItem,
    selected: bool,
    sidebar: bool,
    p: Palette,
    list: &Entity<ListSelection>,
    menu: Option<ItemAction>,
) -> Stateful<Div> {
    let list = list.clone();
    let key = item.key.clone();
    let activate = move |window: &mut Window, cx: &mut App| {
        list.update(cx, |state, cx| {
            if let Some(index) = state.items.iter().position(|item| item.key == key) {
                window.focus(&state.focus, cx);
                state.select(index, cx);
            }
        });
    };
    let click = activate.clone();
    let row = row().id(item.key.clone());
    let row = if sidebar {
        sidebar_row(row, selected, p)
    } else {
        row.w_full()
            .h(px(30.))
            .pl_2()
            .pr(px(10.))
            .rounded(px(6.))
            .when(selected, |row| {
                row.bg(p.accent.opacity(0.13))
                    .font_weight(FontWeight::SEMIBOLD)
            })
    };
    row.role(Role::ListBoxOption)
        .aria_label(item.label.clone())
        .aria_selected(selected)
        .aria_position_in_set(index + 1)
        .cursor_pointer()
        .when(selected, |row| row.aria_active_descendant())
        .children(item.symbol.map(|symbol| icon(symbol, p.accent)))
        .child(
            label(item.label.clone(), 13., p.foreground)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(label(if selected { "✓" } else { "" }, 12., p.foreground).w(px(14.)))
        .when_some(menu, |row, menu| {
            let item = item.clone();
            row.on_mouse_down(gpui::MouseButton::Right, move |_, _, cx| {
                let item = item.clone();
                let menu = menu.clone();
                cx.defer(move |cx| menu(item, cx));
            })
        })
        .on_click(move |_, window, cx| click(window, cx))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            activate(window, cx)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_matches_identity_across_reorder_and_filter() {
        let item = |key: &'static str| ListItem {
            key: key.into(),
            label: "Duplicate label".into(),
            symbol: None,
        };
        let selected = item("second");
        assert_eq!(
            matching_index(&[item("second"), item("first")], Some(&selected)),
            Some(0)
        );
        assert_eq!(matching_index(&[item("first")], Some(&selected)), None);
    }

    #[test]
    fn arrows_enter_selection_and_stop_at_boundaries() {
        assert_eq!(adjacent(None, 0, "down"), None);
        assert_eq!(adjacent(None, 500, "down"), Some(0));
        assert_eq!(adjacent(None, 500, "up"), Some(499));
        assert_eq!(adjacent(Some(0), 500, "up"), Some(0));
        assert_eq!(adjacent(Some(27), 500, "down"), Some(28));
        assert_eq!(adjacent(Some(499), 500, "down"), Some(499));
        assert_eq!(adjacent(Some(27), 500, "tab"), None);
    }
}
