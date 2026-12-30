//! A menu that GPUI draws, for systems without a native menu in the app. macOS
//! keeps its AppKit menu. A menu stays inside its window.

mod keys;

use crate::{BackTab, MenuPort, Palette, Tab, radius, typography};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem, MenuShortcut};
use gpui::{
    Anchor, AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Global, KeyBinding,
    KeyDownEvent, MouseButton, Pixels, Render, RenderOnce, Role, ScrollHandle, SharedString,
    Subscription, Toggled, Window, WindowId, anchored, deferred, div, point, prelude::*, px,
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

gpui::actions!(gh_menu, [Up, Down, First, Last, Confirm, Dismiss]);

const CONTEXT: &str = "GhMenu";
/// Letters that follow each other faster than this are one search.
const TYPING: Duration = Duration::from_millis(800);
const MARGIN: Pixels = px(4.);

/// Binds the keys of every menu. Call it once.
pub fn bind_menu_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("home", First, context),
        KeyBinding::new("end", Last, context),
        KeyBinding::new("enter", Confirm, context),
        KeyBinding::new("escape", Dismiss, context),
        KeyBinding::new("tab", Dismiss, context),
        KeyBinding::new("shift-tab", Dismiss, context),
    ]);
}

/// Menus that GPUI draws. The app calls `bind_menu_keys` once, and each window
/// that opens menus draws `menu_layer`.
pub struct GpuiMenus;

/// The open menu of each window.
#[derive(Default)]
struct Menus {
    open: HashMap<WindowId, Entity<MenuView>>,
    closed_windows: Option<Subscription>,
}

impl Global for Menus {}

impl MenuPort for GpuiMenus {
    fn show_menu(
        &self,
        model: &Menu,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        completion: Box<dyn FnOnce(Option<String>)>,
    ) {
        if cx.default_global::<Menus>().closed_windows.is_none() {
            let closed = cx.on_window_closed(|cx, window| {
                let Some(menu) = cx.default_global::<Menus>().open.remove(&window) else {
                    return;
                };
                if let Some(completion) = menu.update(cx, |menu, _| menu.completion.0.take()) {
                    // The owner may update the app, so it runs outside this update.
                    cx.spawn(async move |_| completion(None)).detach();
                }
            });
            cx.default_global::<Menus>().closed_windows = Some(closed);
        }
        let id = window.window_handle().window_id();
        if let Some(previous) = cx.default_global::<Menus>().open.get(&id).cloned() {
            previous.update(cx, |menu, cx| menu.close(None, window, cx));
        }
        let menu = cx.new(|cx| MenuView::new(model.clone(), anchor, completion, window, cx));
        let focus = menu.read(cx).focus.clone();
        window.focus(&focus, cx);
        cx.default_global::<Menus>().open.insert(id, menu);
        window.refresh();
    }
}

/// Whether a drawn menu is open in this window.
pub fn menu_is_open(window: &Window, cx: &App) -> bool {
    let id = window.window_handle().window_id();
    cx.try_global::<Menus>()
        .is_some_and(|menus| menus.open.contains_key(&id))
}

/// Draws the open menu of a window above everything else in it.
pub fn menu_layer() -> impl IntoElement {
    Layer
}

#[derive(IntoElement)]
struct Layer;

impl RenderOnce for Layer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = window.window_handle().window_id();
        let menu = cx
            .try_global::<Menus>()
            .and_then(|menus| menus.open.get(&id).cloned());
        div().absolute().children(menu)
    }
}

/// Runs the callback of the owner once, also when the window goes away.
struct Completion(Option<Box<dyn FnOnce(Option<String>)>>);

impl Drop for Completion {
    fn drop(&mut self) {
        if let Some(completion) = self.0.take() {
            completion(None);
        }
    }
}

struct MenuView {
    model: Menu,
    anchor: Bounds<Pixels>,
    completion: Completion,
    /// Where the focus returns to.
    opener: Option<FocusHandle>,
    focus: FocusHandle,
    /// One handle for each entry, so that a screen reader follows the keyboard.
    rows: Vec<FocusHandle>,
    highlighted: Option<usize>,
    typed: String,
    typed_at: Option<Instant>,
    scroll: ScrollHandle,
    /// Window activation, window size, and keys that must not act below.
    _subscriptions: [Subscription; 3],
}

impl MenuView {
    fn new(
        model: Menu,
        anchor: Bounds<Pixels>,
        completion: Box<dyn FnOnce(Option<String>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let activation = cx.observe_window_activation(window, |menu, window, cx| {
            if !window.is_window_active() {
                menu.close(None, window, cx);
            }
        });
        // The menu stays at its anchor, so a resize closes it.
        let size = window.viewport_size();
        let resize = cx.observe_window_bounds(window, move |menu, window, cx| {
            if window.viewport_size() != size {
                menu.close(None, window, cx);
            }
        });
        // Shortcuts of the window are dispatched before the menu sees a key.
        let id = window.window_handle().window_id();
        let shortcuts = cx.intercept_keystrokes(move |event, window, cx| {
            let keys = &event.keystroke;
            let modified = keys.modifiers.control || keys.modifiers.alt || keys.modifiers.platform;
            // Alt-F4 still closes the window.
            if modified && keys.key != "f4" && window.window_handle().window_id() == id {
                cx.stop_propagation();
            }
        });
        Self {
            rows: model.entries.iter().map(|_| cx.focus_handle()).collect(),
            model,
            anchor,
            completion: Completion(Some(completion)),
            opener: window.focused(cx),
            focus: cx.focus_handle(),
            highlighted: None,
            typed: String::new(),
            typed_at: None,
            scroll: ScrollHandle::new(),
            _subscriptions: [activation, resize, shortcuts],
        }
    }

    fn close(&mut self, choice: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.0.take() else {
            return;
        };
        let id = window.window_handle().window_id();
        cx.default_global::<Menus>().open.remove(&id);
        if let Some(opener) = &self.opener {
            window.focus(opener, cx);
        }
        // The owner gets the choice outside any update.
        cx.spawn(async move |_, _| completion(choice)).detach();
        window.refresh();
    }

    fn choosable(&self) -> Vec<Option<&str>> {
        self.model
            .entries
            .iter()
            .map(|entry| match entry {
                MenuEntry::Item(item) if item.enabled => Some(item.title.as_str()),
                _ => None,
            })
            .collect()
    }

    fn highlight(&mut self, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = row else { return };
        self.highlighted = Some(row);
        window.focus(&self.rows[row], cx);
        self.scroll.scroll_to_item(row);
        cx.notify();
    }

    fn step(
        &mut self,
        from: Option<usize>,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = keys::step(&self.choosable(), from, forward);
        self.highlight(row, window, cx);
    }

    fn choose(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(MenuEntry::Item(item)) = self.model.entries.get(row)
            && item.enabled
        {
            self.close(Some(item.id.clone()), window, cx);
        }
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.highlighted {
            self.choose(row, window, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let Some(letters) = keystroke
            .key_char
            .clone()
            .or_else(|| (keystroke.key.chars().count() == 1).then(|| keystroke.key.clone()))
        else {
            return;
        };
        if self.typed_at.is_none_or(|at| at.elapsed() > TYPING) {
            self.typed.clear();
        }
        // This runs before the focused row, which would take the release of
        // Space as a click.
        cx.stop_propagation();
        if letters == " " && self.typed.is_empty() {
            self.confirm(window, cx);
            return;
        }
        self.typed.push_str(&letters);
        self.typed_at = Some(Instant::now());
        let row = keys::find(&self.choosable(), self.highlighted, &self.typed);
        self.highlight(row, window, cx);
    }

    fn row(&self, index: usize, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        match &self.model.entries[index] {
            MenuEntry::Separator => div()
                .flex_none()
                .h(px(1.))
                .my(px(4.))
                .bg(p.separator)
                .into_any_element(),
            MenuEntry::Section(title) => div()
                .flex_none()
                .px(px(8.))
                .py(px(3.))
                .text_size(px(typography::CAPTION))
                .text_color(p.secondary)
                .child(SharedString::from(title.clone()))
                .into_any_element(),
            MenuEntry::Item(item) => self.item(index, item, p, cx),
        }
    }

    fn item(
        &self,
        index: usize,
        item: &MenuItem,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let highlighted = self.highlighted == Some(index);
        let color = match (highlighted, item.enabled) {
            (true, _) => p.background,
            (false, true) => p.foreground,
            (false, false) => p.secondary,
        };
        let hint = item.shortcut.as_ref().map(shortcut_hint);
        // GPUI has no disabled state for accessibility, so the label says it.
        let mut name = item.title.clone();
        if !item.enabled {
            name.push_str(", unavailable");
        }
        div()
            .id(("gh-menu-item", index))
            .role(if item.checked {
                Role::MenuItemCheckBox
            } else {
                Role::MenuItem
            })
            .aria_label(SharedString::from(name))
            .when(item.checked, |row| row.aria_toggled(Toggled::True))
            .when_some(hint.clone(), |row, hint| {
                row.aria_keyshortcuts(SharedString::from(hint))
            })
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(26.))
            .px(px(8.))
            .rounded(px(radius::CONTROL))
            .text_color(color)
            .when(highlighted, |row| row.bg(p.accent))
            .child(
                div()
                    .w(px(12.))
                    .flex_none()
                    .children(item.checked.then_some("✓")),
            )
            .child(div().flex_1().child(SharedString::from(item.title.clone())))
            .children(hint.map(|hint| {
                div()
                    .text_color(if highlighted { color } else { p.secondary })
                    .child(SharedString::from(hint))
            }))
            .when(item.enabled, |row| {
                row.track_focus(&self.rows[index])
                    .on_mouse_move(cx.listener(move |menu, _, window, cx| {
                        if menu.highlighted != Some(index) {
                            menu.highlight(Some(index), window, cx);
                        }
                    }))
                    .on_click(cx.listener(move |menu, _, window, cx| {
                        menu.choose(index, window, cx);
                    }))
            })
            .into_any_element()
    }
}

/// The hint of a shortcut with the names of Linux and Windows, where the Command
/// key of a model is Ctrl.
fn shortcut_hint(shortcut: &MenuShortcut) -> String {
    let mut parts = Vec::new();
    if shortcut.command || shortcut.control {
        parts.push("Ctrl".to_owned());
    }
    if shortcut.option {
        parts.push("Alt".to_owned());
    }
    if shortcut.shift {
        parts.push("Shift".to_owned());
    }
    parts.push(shortcut.key.to_uppercase());
    parts.join("+")
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window.appearance(), true);
        let viewport = window.viewport_size();
        let rows: Vec<_> = (0..self.model.entries.len())
            .map(|index| self.row(index, p, cx))
            .collect();
        macro_rules! dismiss {
            () => {
                cx.listener(|menu, _, window, cx| menu.close(None, window, cx))
            };
        }
        let list = div()
            .id("gh-menu")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(Role::Menu)
            .aria_label(SharedString::from(self.model.title.clone()))
            .occlude()
            .flex()
            .flex_col()
            .min_w(px(200.))
            .max_w(viewport.width - MARGIN * 2.)
            .max_h(viewport.height - MARGIN * 2.)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(4.))
            .rounded(px(radius::SETTINGS_CARD))
            .border_1()
            .border_color(p.border)
            .bg(p.content)
            .shadow_lg()
            .text_color(p.foreground)
            .text_size(px(typography::BODY))
            .on_action(cx.listener(|menu, _: &Up, window, cx| {
                menu.step(menu.highlighted, false, window, cx)
            }))
            .on_action(cx.listener(|menu, _: &Down, window, cx| {
                menu.step(menu.highlighted, true, window, cx)
            }))
            .on_action(cx.listener(|menu, _: &First, window, cx| menu.step(None, true, window, cx)))
            .on_action(cx.listener(|menu, _: &Last, window, cx| menu.step(None, false, window, cx)))
            .on_action(cx.listener(|menu, _: &Confirm, window, cx| menu.confirm(window, cx)))
            .on_action(cx.listener(|menu, _: &Dismiss, window, cx| menu.close(None, window, cx)))
            // An app that binds Tab for the whole window takes it from the menu.
            .on_action(cx.listener(|menu, _: &Tab, window, cx| menu.close(None, window, cx)))
            .on_action(cx.listener(|menu, _: &BackTab, window, cx| menu.close(None, window, cx)))
            .capture_key_down(cx.listener(Self::key))
            .children(rows);
        // A press outside closes the menu and reaches nothing below it.
        let outside = div()
            .w(viewport.width)
            .h(viewport.height)
            .occlude()
            .on_mouse_down(MouseButton::Left, dismiss!())
            .on_mouse_down(MouseButton::Right, dismiss!())
            .on_mouse_down(MouseButton::Middle, dismiss!());
        div()
            .child(deferred(anchored().position(point(px(0.), px(0.))).child(outside)).priority(1))
            .child(
                deferred(
                    anchored()
                        .attach(self.anchor, Anchor::BottomLeft)
                        .anchor(Anchor::TopLeft)
                        .snap_to_window_with_margin(MARGIN)
                        .child(list),
                )
                .priority(2),
            )
    }
}

#[cfg(test)]
mod tests;
