//! A proof that GPUI can draw the Conversation tree natively, with selection,
//! copy and links. The shipping Conversation does not use it yet.

mod blocks;
mod flow;
mod flow_images;
mod head;
mod model;
mod pointer;
mod render;
mod rows;
#[cfg(feature = "render-fixture")]
pub mod samples;
mod select;
mod slots;
mod text;
mod update;

#[cfg(test)]
mod tests;

pub use head::Head;
pub use model::{Row, RowKind, Source, Verdict};

use super::pictures::{Pictures, Shots};
use crate::commands::ShowMenu;
use gh_design_system::{BackTab, Copy, Palette, Press, SelectAll, Tab};
use gh_presentation::menu::{Menu, MenuEntry, MenuItem};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, FocusHandle, KeyDownEvent,
    ListAlignment, ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, Window,
    canvas, div, prelude::*, px, size,
};
use model::{Body, Shows, row::CARD};
use render::Marks;
use select::{Pos, Selection};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};
use text::Registry;

pub type OpenLink = Rc<dyn Fn(&str, &mut App)>;

/// The distance that an arrow key scrolls.
const LINE_STEP: f32 = 40.;
/// In place of a link number: the Tab position is the summary of a `details`.
const SUMMARY: usize = usize::MAX;

pub struct ConversationView {
    authors: Vec<update::Author>,
    /// The pictures that the viewer has loaded.
    pictures: Pictures,
    shots: Rc<Shots>,
    /// The arrival that the rows were last measured for.
    measured: u64,
    keys: Vec<update::Key>,
    bodies: Vec<Body>,
    list: ListState,
    focus: FocusHandle,
    open: OpenLink,
    menu: ShowMenu,
    registry: Registry,
    selection: Option<Selection>,
    pointer: pointer::Pointer,
    /// Where Tab is: a card, a text and a link of that text, or `SUMMARY`.
    keyboard: Option<(usize, usize, usize)>,
    /// The `details` that differ from their first state.
    toggled: HashSet<(usize, usize)>,
    /// The card, text and byte that the list is scrolling to.
    reveal: Option<(usize, usize, usize)>,
    /// The view is as high as its comments, inside another view that scrolls.
    flow: bool,
    /// The status card is wide enough for a count beside its name.
    wide_status: bool,
}

impl ConversationView {
    pub fn new(sources: &[Source], open: OpenLink, menu: ShowMenu, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            authors: sources.iter().map(update::Author::of).collect(),
            keys: update::Key::all(sources),
            bodies: sources.iter().map(Body::new).collect(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            focus: cx.focus_handle(),
            open,
            menu,
            registry: Default::default(),
            selection: None,
            pointer: Default::default(),
            keyboard: None,
            toggled: HashSet::new(),
            reveal: None,
            flow: false,
            wide_status: false,
            pictures: Default::default(),
            shots: Default::default(),
            measured: 0,
        };
        let rows = view.bodies.iter().map(rows::count).sum();
        view.list.splice(0..0, rows);
        view.arrange();
        view
    }

    /// For a thread: all comments are laid out, and the view does not scroll.
    pub fn flowing(mut self) -> Self {
        self.flow = true;
        self
    }

    pub(super) fn with_pictures(mut self, pictures: Pictures, shots: Rc<Shots>) -> Self {
        self.pictures = pictures;
        self.shots = shots;
        self
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    pub fn scroll_by(&mut self, distance: f32, cx: &mut Context<Self>) {
        self.list.scroll_by(px(distance));
        cx.notify();
    }

    /// Where each link of the last frame is, for fixtures.
    pub fn link_places(&self) -> Vec<(String, f32, f32)> {
        let mut out = Vec::new();
        for (&(card, text), placed) in self.registry.borrow().iter() {
            for (range, url) in &self.bodies[card].texts[text].links {
                if let Some(at) = placed.layout.position_for_index(range.start) {
                    let middle = at.y + placed.layout.line_height() / 2.;
                    out.push((url.clone(), f32::from(at.x) + 4., middle.into()));
                }
            }
        }
        out
    }

    /// Where each text of the last frame starts, for fixtures.
    pub fn text_places(&self) -> Vec<(usize, String, [f32; 4])> {
        self.registry
            .borrow()
            .iter()
            .map(|(&(card, text), placed)| {
                let b = placed.layout.bounds();
                let text = &self.bodies[card].texts[text].text;
                let start: String = text.chars().take(30).collect();
                let rect = [b.left(), b.top(), b.size.width, b.size.height].map(f32::from);
                (card, start, rect)
            })
            .collect()
    }

    pub fn selected_text(&self) -> Option<String> {
        self.selection
            .as_ref()?
            .copied(&self.bodies, |card, within| self.shown(card, within))
    }

    fn is_open(&self, card: usize, details: usize, open: bool) -> bool {
        open != self.toggled.contains(&(card, details))
    }

    /// Whether every `details` around a text is open.
    fn shown(&self, card: usize, within: &[usize]) -> bool {
        let shows = self.bodies[card].shows;
        fn first_state(nodes: &[model::Node], wanted: usize) -> Option<bool> {
            use model::Node;
            nodes.iter().find_map(|node| match node {
                Node::Details {
                    id, open, content, ..
                } => (*id == wanted)
                    .then_some(*open)
                    .or_else(|| first_state(content, wanted)),
                Node::Quote(content) | Node::Alert(_, content) => first_state(content, wanted),
                Node::List(items) => items
                    .iter()
                    .find_map(|item| first_state(&item.content, wanted)),
                Node::Table { rows, .. } => rows
                    .iter()
                    .flatten()
                    .find_map(|cell| first_state(&cell.content, wanted)),
                _ => None,
            })
        }
        if shows == Shows::Hidden {
            return false;
        }
        within.iter().all(|id| {
            if *id == CARD {
                return shows == Shows::All;
            }
            first_state(&self.bodies[card].nodes, *id)
                .is_some_and(|open| self.is_open(card, *id, open))
        })
    }

    fn toggle(&mut self, card: usize, details: usize, cx: &mut Context<Self>) {
        if !self.toggled.remove(&(card, details)) {
            self.toggled.insert((card, details));
        }
        self.registry.borrow_mut().clear();
        if details == CARD {
            self.arrange();
        } else {
            self.list.remeasure_items(self.rows(card));
        }
        cx.notify();
    }

    /// Whether a card or thread is open now.
    fn card_open(&self, card: usize) -> bool {
        let row = self.bodies[card].row.as_ref();
        row.is_none_or(|parts| self.is_open(card, CARD, parts.chevron.is_none() || parts.row.open))
    }

    /// Gives each card the rows that it shows: all, its header, or none below
    /// a closed card.
    fn arrange(&mut self) {
        let mut shows = Vec::with_capacity(self.bodies.len());
        // The rows above come first in the list.
        let mut above = HashMap::new();
        for (card, body) in self.bodies.iter().enumerate() {
            let parts = body.row.as_ref();
            let hidden = parts
                .and_then(|parts| parts.row.parent.as_deref())
                .and_then(|parent| above.get(parent))
                .is_some_and(|&closed: &bool| closed);
            let closed = !self.card_open(card);
            if let Some(parts) = parts {
                above.insert(parts.id.as_str(), hidden || closed);
            }
            shows.push(match (hidden, closed) {
                (true, _) => Shows::Hidden,
                (false, true) => Shows::Header,
                (false, false) => Shows::All,
            });
        }
        // From the end, so the rows before a change keep their places.
        for (card, shows) in shows.into_iter().enumerate().rev() {
            if self.bodies[card].shows == shows {
                continue;
            }
            let old = self.rows(card);
            self.bodies[card].shows = shows;
            self.list.splice(old, rows::count(&self.bodies[card]));
        }
    }

    /// The address of a link, if it still exists.
    fn url(&self, (card, text, link): (usize, usize, usize)) -> Option<String> {
        let links = &self.bodies.get(card)?.texts.get(text)?.links;
        links.get(link).map(|(_, url)| url.clone())
    }

    fn marks(&self, card: usize, text: usize, plain: &str) -> Marks {
        let links = &self.bodies[card].texts[text].links;
        Marks {
            selected: self
                .selection
                .as_ref()
                .and_then(|selection| selection.in_text(card, text, plain))
                .filter(|range| !range.is_empty()),
            focused: self
                .keyboard
                .filter(|(c, t, _)| (*c, *t) == (card, text))
                .and_then(|(_, _, link)| match link {
                    SUMMARY => Some(0..plain.len()),
                    link => links.get(link).map(|(range, _)| range.clone()),
                }),
        }
    }

    /// The summaries and links that Tab moves over, in reading order.
    fn stops(&self) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for (card, body) in self.bodies.iter().enumerate() {
            for (index, text) in body.texts.iter().enumerate() {
                if self.shown(card, &text.within) {
                    if body.summaries.contains_key(&index) {
                        out.push((card, index, SUMMARY));
                    }
                    out.extend((0..text.links.len()).map(|link| (card, index, link)));
                }
            }
        }
        out
    }

    /// Tab moves over the stops. It leaves the view after the last one.
    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let stops = self.stops();
        let at = self
            .keyboard
            .and_then(|current| stops.iter().position(|stop| *stop == current));
        let next = match (at, forward) {
            (None, true) => stops.first(),
            (None, false) => stops.last(),
            (Some(at), true) => stops.get(at + 1),
            (Some(at), false) => at.checked_sub(1).and_then(|at| stops.get(at)),
        };
        self.keyboard = next.copied();
        match self.keyboard {
            Some((card, text, link)) => {
                let links = &self.bodies[card].texts[text].links;
                let byte = links.get(link).map_or(0, |(range, _)| range.start);
                if !self.in_view(card, text, byte) {
                    self.scroll_to_text(card, text, byte);
                }
            }
            None if forward => window.focus_next(cx),
            None => window.focus_prev(cx),
        }
        cx.notify();
    }

    /// Whether the last frame showed the row of a byte.
    fn in_view(&self, card: usize, text: usize, byte: usize) -> bool {
        let view = self.list.viewport_bounds();
        // A copy button draws no text. The name before it stands for it.
        let empty = self.bodies[card].texts[text].text.is_empty();
        let text = text - usize::from(empty && text > 0);
        self.registry
            .borrow()
            .get(&(card, text))
            .is_some_and(|placed| {
                placed.layout.position_for_index(byte).is_some_and(|at| {
                    at.y >= view.top() && at.y + placed.layout.line_height() <= view.bottom()
                })
            })
    }

    /// Enter and Space act on the highlighted stop, or page down.
    fn activate(&mut self, cx: &mut Context<Self>) {
        let Some((card, text, link)) = self.keyboard else {
            return self.page(1., cx);
        };
        if link == SUMMARY {
            if let Some(&details) = self.bodies[card].summaries.get(&text) {
                self.toggle(card, details, cx);
            }
        } else if let Some(url) = self.url((card, text, link)) {
            self.follow(card, &url, cx);
        }
    }

    /// Scrolls by nearly the height of the view.
    fn page(&mut self, direction: f32, cx: &mut Context<Self>) {
        let height = f32::from(self.list.viewport_bounds().size.height);
        self.scroll_by(direction * (height - LINE_STEP).max(LINE_STEP), cx);
    }

    /// The keys that scroll. Space is the `Press` action of the app.
    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if self.flow || modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        match key {
            "up" => self.scroll_by(-LINE_STEP, cx),
            "down" => self.scroll_by(LINE_STEP, cx),
            "pageup" => self.page(-1., cx),
            "pagedown" => self.page(1., cx),
            "space" if modifiers.shift => self.page(-1., cx),
            "home" => {
                self.list.scroll_to(ListOffset::default());
                cx.notify();
            }
            "end" => {
                self.list.scroll_to(ListOffset {
                    item_ix: self.list.item_count(),
                    offset_in_item: px(0.),
                });
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    /// The menu of a right click, which copies the selection.
    fn context_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let model = Menu {
            title: "Selection".into(),
            entries: vec![MenuEntry::Item(MenuItem {
                id: "copy".into(),
                title: "Copy".into(),
                checked: false,
                enabled: self.selected_text().is_some(),
                shortcut: None,
            })],
        };
        let view = cx.weak_entity();
        let complete = move |choice: Option<String>, cx: &mut App| {
            if choice.as_deref() == Some("copy") {
                view.update(cx, |view, cx| view.write_selection(cx)).ok();
            }
        };
        let anchor = Bounds::new(event.position, size(px(0.), px(0.)));
        (self.menu)(&model, anchor, window, Box::new(complete), cx);
    }

    fn write_selection(&self, cx: &mut App) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        self.write_selection(cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.bodies.len().checked_sub(1) else {
            return;
        };
        let text = self.bodies[card].texts.len().saturating_sub(1);
        self.selection = Some(Selection {
            anchor: Pos::default()..Pos::default(),
            head: Pos {
                card,
                text,
                byte: usize::MAX,
            },
        });
        self.write_primary(cx);
        cx.notify();
    }
}

impl gpui::Render for ConversationView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::for_window(window.appearance(), true);
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        // Each frame registers the texts that it draws.
        self.registry.borrow_mut().clear();
        // A picture can change the height of its row. The list keeps its place.
        if self.measured != self.shots.arrived() {
            self.measured = self.shots.arrived();
            let count = self.list.item_count();
            self.list.remeasure_items(0..count);
        }
        let cards = if self.flow {
            flow::rows(self, p, dark, cx)
        } else {
            flow::list(self, p, dark, cx)
        };
        div()
            .id("conversation-native")
            .when(!self.flow, |view| view.size_full().bg(p.content))
            .text_color(p.foreground)
            .font_family(render::SANS)
            .cursor(if self.pointer.over_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .track_focus(&self.focus)
            .tab_index(0)
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::context_menu))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|view, _: &Tab, window, cx| view.step(true, window, cx)))
            .on_action(cx.listener(|view, _: &BackTab, window, cx| view.step(false, window, cx)))
            .on_action(cx.listener(|view, _: &Press, _, cx| view.activate(cx)))
            .child(cards)
            .child(follow_pointer(cx.entity()))
    }
}

/// An element hears the pointer only while it is over it. A drag that leaves
/// the view must still scroll, so this listens to the window.
fn follow_pointer(view: gpui::Entity<ConversationView>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble {
                    view.update(cx, |view, cx| view.moved(event, window, cx));
                }
            });
        },
    )
    .absolute()
    .size_0()
}
