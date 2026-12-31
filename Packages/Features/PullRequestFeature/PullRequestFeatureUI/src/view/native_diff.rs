//! All file diffs in one scroll.

mod cards;
mod code;
mod columns;
mod groups;
mod headers;
mod highlight;
mod line;
mod lines;
mod paint;
mod patches;
mod places;
mod pointer;
mod scrolls;
mod separators;
mod styles;
#[cfg(test)]
pub(super) mod tests;
pub(super) mod text;
mod theme;
mod viewed;

use super::Viewer;
use crate::view::scroll_bar::ScrollBar;
use crate::{
    commands::handle,
    state::{FileFocus, State},
};
use gpui::{
    Bounds, Context, Entity, FocusHandle, KeyDownEvent, Pixels, Role, ScrollEvent, SharedString,
    Subscription, Task, Window, div, prelude::*, px,
};
use patches::Parsed;
use pull_request_feature_core::{
    document,
    native_diff::{FileDiff, Layout},
    state::Resource,
};
use std::{collections::BTreeMap, sync::Arc, time::SystemTime};
use styles::Styles;
use theme::Theme;

pub use highlight::is_styling;

const HEADER: f64 = 44.;
const TOP: f64 = 8.;
const BOTTOM: f64 = 12.;
const FILE_GAP: f64 = 12.;
const MESSAGE: f64 = 36.;
const INSET: Pixels = px(12.);

struct File {
    path: SharedString,
    additions: u32,
    deletions: u32,
    viewed: bool,
    /// A change is on its way to GitHub.
    pending: bool,
    /// GitHub did not confirm a change. The next press asks again.
    retry: bool,
    error: Option<SharedString>,
    collapsed: bool,
    /// Neither folded nor viewed: the diff can open at it.
    open: bool,
    /// The message if GitHub sent no text and no reason.
    empty: SharedString,
    body: Body,
    slots: Vec<cards::Slot>,
}

enum Body {
    Diff(Arc<FileDiff>, Arc<Layout>),
    Message(SharedString),
}

impl File {
    fn height(&self) -> f64 {
        match &self.body {
            _ if self.collapsed => 0.,
            Body::Diff(_, layout) => f64::from(layout.height) + self.cards_height(),
            Body::Message(_) => MESSAGE + self.cards_height(),
        }
    }
}

/// The first frames that showed code, for the measurements.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    pub line: Option<SystemTime>,
    pub color: Option<SystemTime>,
}

/// The version and order of the files, the permissions and a failed read, and the numbers of files
/// and patches.
/// What the files were last made from: the version, the order, what is allowed, the
/// sizes, and whether a write runs or the session ended.
type Stamp = (u64, u64, [bool; 4], [usize; 2], [bool; 2]);

pub struct NativeDiff {
    viewer: u64,
    focus: FocusHandle,
    /// The view or one of its controls had the focus in the last frame.
    focused: bool,
    focus_lost: Option<Subscription>,
    files: Vec<File>,
    /// The top of each file, then the end of the last one.
    tops: Vec<f64>,
    parsed: BTreeMap<SharedString, Parsed>,
    /// The unmodified lines that are open, by file.
    opened: BTreeMap<SharedString, separators::Opened>,
    expandable: bool,
    parsing: Vec<Task<()>>,
    /// The versions of the files and patches, and the number of patches that the view has.
    received: ([u64; 3], usize),
    /// The last read of the patches failed.
    failed: bool,
    stamp: Option<Stamp>,
    /// Shows the old file beside the new one.
    split: bool,
    hide_whitespace: bool,
    wrap: bool,
    allows_viewed: bool,
    allows_comments: bool,
    /// The changes of the host.
    writes: crate::host::Writes,
    navigation: Option<u64>,
    /// A file or a line of a link that is not in the view yet.
    target: Option<FileFocus>,
    /// The person scrolled, clicked or used a key here, or went to a place. Before that the
    /// diff opens at the first file that is not folded.
    touched: bool,
    scroll: f64,
    bounds: Bounds<Pixels>,
    visible_file: Option<SharedString>,
    styles: Styles,
    bar: ScrollBar,
    cards: cards::Cards,
    /// The lines that are selected for a comment.
    lines: Option<lines::Selected>,
    /// The text that is selected for a copy.
    text: Option<text::Text>,
    pointer: pointer::Pointer,
    theme: Theme,
    pub marks: Marks,
}

impl Viewer {
    pub(super) fn native_document(&mut self, cx: &mut Context<Self>) -> Entity<NativeDiff> {
        self.request_drawn_avatars();
        let (pictures, shots) = (self.avatars.clone(), self.shots.clone());
        let id = self.id;
        let view = self
            .native_diff
            .get_or_insert_with(|| cx.new(|cx| NativeDiff::new(id, cx)))
            .clone();
        view.update(cx, |view, cx| {
            view.set_layout(self.style == "split", self.hide_whitespace);
            view.set_wrap(self.wrap);
            view.writes = self.host.writes;
            // One commit has no Viewed and no comments on lines.
            if self.state.commits.choice.is_some() {
                (view.writes.viewed, view.writes.lines) = (false, false);
            }
            view.set_pictures(pictures, shots);
            view.sync(
                self.state.shown(),
                &self.sidebar.paths,
                self.sidebar.epoch(),
                cx,
            );
        });
        view
    }
}

impl NativeDiff {
    fn new(viewer: u64, cx: &mut Context<Self>) -> Self {
        columns::measure(cx);
        Self {
            viewer,
            focus: cx.focus_handle().tab_stop(true),
            focused: false,
            focus_lost: None,
            files: Vec::new(),
            tops: vec![TOP],
            parsed: BTreeMap::new(),
            opened: BTreeMap::new(),
            expandable: true,
            parsing: Vec::new(),
            received: ([0; 3], 0),
            failed: false,
            stamp: None,
            split: false,
            hide_whitespace: false,
            wrap: false,
            allows_viewed: false,
            allows_comments: false,
            writes: crate::host::Writes::ALL,
            navigation: None,
            target: None,
            touched: false,
            scroll: 0.,
            bounds: Bounds::default(),
            visible_file: None,
            styles: Styles::default(),
            bar: ScrollBar::default(),
            cards: cards::Cards::default(),
            lines: None,
            text: None,
            pointer: pointer::Pointer::default(),
            theme: Theme::new(false),
            marks: Marks::default(),
        }
    }

    /// Takes the files and the new patches. A background task reads the patch text.
    fn sync(&mut self, state: &State, paths: &[String], order: u64, cx: &mut Context<Self>) {
        let can_comment = document::can_comment(state) && self.writes.lines;
        let allowed = [
            state.file_viewed_available(),
            can_comment,
            can_comment && state.file_actions_available(),
            state.errors.contains_key(&Resource::Patch),
        ];
        let sizes = [paths.len(), state.patches.len()];
        let held = [state.writes.phase().is_some(), state.ended];
        let stamp = (state.files_version, order, allowed, sizes, held);
        if self.stamp == Some(stamp) && self.navigation == Some(state.navigation) {
            return;
        }
        self.stamp = Some(stamp);
        [self.allows_viewed, _, self.allows_comments, self.failed] = allowed;
        self.receive(state, cx);
        let rows: BTreeMap<_, _> = state
            .files
            .rows
            .iter()
            .map(|file| (file.path.as_str(), file))
            .collect();
        let statuses = state.viewed_statuses();
        let files = paths.iter().filter_map(|path| {
            let file = rows.get(path.as_str())?;
            let status = statuses.get(path.as_str());
            let empty = match file.change_type.as_str() {
                "RENAMED" if file.additions + file.deletions == 0 => "Renamed without changes",
                _ if file.additions + file.deletions == 0 => "Binary or empty file",
                _ => "GitHub sent no text diff for this file",
            };
            Some(File {
                path: path.into(),
                additions: file.additions,
                deletions: file.deletions,
                viewed: file.viewer_viewed_state == "VIEWED",
                pending: status.is_some_and(|status| status.pending),
                retry: status.is_some_and(|status| status.retry),
                error: status
                    .and_then(|status| status.error)
                    .map(SharedString::from),
                collapsed: state.is_collapsed(file),
                open: !state.is_folded(file),
                empty: empty.into(),
                body: Body::Message(empty.into()),
                slots: Vec::new(),
            })
        });
        let files = files.collect();
        if self.navigation != Some(state.navigation) {
            self.cards.jump = cards::Jump::of(state);
        }
        self.sync_cards(state, paths, cx);
        self.arrange(|view| view.files = files);
        self.sync_expansions(state);
        if self.navigation != Some(state.navigation) {
            self.navigation = Some(state.navigation);
            // The file that a list selects on its own is no place to go to.
            self.target = state.selected.clone().filter(|_| state.navigation > 0);
        }
        // A link, a choice in the list and a change of "Viewed" end the choice of a start.
        self.touched |= state.navigation > 0 || !statuses.is_empty();
        if !self.touched {
            self.choose_start(state, cx);
        }
        self.reveal();
        self.report_visible_file(cx);
        cx.notify();
    }

    /// Takes the files again, also if nothing changed, when this view returns.
    pub(super) fn resync(&mut self) {
        self.stamp = None;
    }

    /// The person chose a change of the files, so the diff no longer looks for its start.
    pub(super) fn keep_place(&mut self) {
        self.touched = true;
    }

    /// Changes the files, and keeps the same code at the top of the view.
    fn arrange(&mut self, change: impl FnOnce(&mut Self)) {
        let anchor = (self.scroll > 0.)
            .then(|| self.file_at(self.scroll))
            .flatten()
            .map(|index| {
                let file = &self.files[index];
                (
                    file.path.clone(),
                    file.place(self.scroll - self.tops[index]),
                    file.collapsed,
                )
            });
        change(self);
        self.pointer.hover = None;
        self.tops.clear();
        let mut top = TOP;
        for file in &mut self.files {
            let failed = self.failed;
            let parsed = self.parsed.get(&file.path);
            let parsed = parsed.filter(|parsed| !(parsed.stale && failed));
            file.body = match parsed {
                Some(Parsed {
                    diff: Some((diff, layout)),
                    ..
                }) => Body::Diff(diff.clone(), layout.clone()),
                // A text without a shown diff has only whitespace changes.
                Some(Parsed { base: Some(_), .. }) => {
                    Body::Message("Only whitespace changes, which are hidden".into())
                }
                Some(parsed) => {
                    Body::Message(parsed.unavailable.clone().unwrap_or(file.empty.clone()))
                }
                None if failed => Body::Message("The diff could not be loaded".into()),
                None => Body::Message("Loading the diff…".into()),
            };
            file.slots = match parsed {
                Some(_) => self.cards.slots(&file.path, &file.body),
                None => Vec::new(),
            };
            self.tops.push(top);
            top += HEADER + file.height() + FILE_GAP;
        }
        self.tops.push(top);
        if let Some((path, place, was_collapsed)) = anchor
            && let Some(index) = self.file(&path)
        {
            let file = &self.files[index];
            self.scroll = self.tops[index]
                + match file.collapsed && !was_collapsed {
                    true => 0.,
                    // The place can be below the new end of the file.
                    false => file
                        .position(&place)
                        .min(self.tops[index + 1] - self.tops[index]),
                };
        }
    }

    fn file(&self, path: &str) -> Option<usize> {
        self.files.iter().position(|file| file.path == path)
    }

    fn file_at(&self, y: f64) -> Option<usize> {
        let after = self.tops.partition_point(|top| *top <= y);
        (!self.files.is_empty()).then(|| after.saturating_sub(1).min(self.files.len() - 1))
    }

    /// The height of the document.
    pub fn height(&self) -> f64 {
        self.tops.last().copied().unwrap_or(TOP) - FILE_GAP + BOTTOM
    }

    pub fn viewport(&self) -> Bounds<Pixels> {
        self.bounds
    }

    pub fn scroll(&self) -> f64 {
        self.scroll
    }

    pub fn scroll_to(&mut self, scroll: f64, cx: &mut Context<Self>) {
        self.target = None;
        let end = self.height() - f64::from(self.bounds.size.height);
        let scroll = scroll.min(end).max(0.);
        if scroll != self.scroll {
            self.scroll = scroll;
            self.pointer.hover = None;
            cx.notify();
        }
        self.report_visible_file(cx);
    }

    /// Selects the file at the top of the view in the file list.
    fn report_visible_file(&mut self, cx: &mut Context<Self>) {
        let visible = self
            .file_at(self.scroll)
            .map(|index| self.files[index].path.clone());
        if visible != self.visible_file
            && let Some(path) = visible.clone()
        {
            self.visible_file = visible;
            let viewer = self.viewer;
            cx.defer(move |cx| {
                let Some(window) = handle(viewer, cx) else {
                    return;
                };
                let _ = window.update(cx, |view, _, cx| {
                    if view.follow_visible_file(&path) {
                        cx.notify();
                    }
                });
            });
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        self.touched = true;
        if delta.x.abs() > delta.y.abs() {
            let y = self.scroll + f64::from(event.position.y - self.bounds.origin.y);
            if let Some(index) = self.file_at(y) {
                self.pan(index, f32::from(delta.x), cx);
            }
        } else {
            self.scroll_to(self.scroll - f64::from(delta.y), cx);
        }
        cx.stop_propagation();
    }

    /// Moves the code of one file sideways.
    fn pan(&mut self, index: usize, x: f32, cx: &mut Context<Self>) {
        let width = f32::from(self.bounds.size.width);
        if !self.wrap
            && let Some(parsed) = self.parsed.get_mut(&self.files[index].path)
            && let Some((diff, layout)) = &parsed.diff
        {
            let end = columns::Columns::new(diff, layout, width).end(diff);
            parsed.left = (parsed.left - x).min(end).max(0.);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let page = f64::from(self.bounds.size.height) - HEADER;
        let end = self.height();
        let target = match (key.key.as_str(), key.modifiers.platform) {
            ("up", false) => self.scroll - 40.,
            ("down", false) => self.scroll + 40.,
            ("space", _) if key.modifiers.shift => self.scroll - page,
            ("pageup", _) => self.scroll - page,
            ("space" | "pagedown", _) => self.scroll + page,
            ("home", _) | ("up", true) => 0.,
            ("end", _) | ("down", true) => end,
            _ => return,
        };
        self.scroll_to(target, cx);
        cx.stop_propagation();
    }
}

impl gpui::Render for NativeDiff {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (_, solid) = (crate::commands::commands(cx).appearance)();
        let p = gh_design_system::Palette::for_window(window.appearance(), solid);
        let dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        self.focused = self.focus.contains_focused(window, cx);
        // A control that scrolls away loses the focus. The keys then scroll the document.
        self.focus_lost.get_or_insert_with(|| {
            cx.on_focus_lost(window, |view, window, cx| {
                if view.focused {
                    window.focus(&view.focus, cx);
                }
            })
        });
        if self.theme.dark != dark {
            self.theme = Theme::new(dark);
        }
        div()
            .id("native-diff")
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label("Pull request file diffs")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.content)
            .capture_any_mouse_down(cx.listener(|view, _, _, _| view.touched = true))
            .capture_key_down(cx.listener(|view, _, _, _| view.touched = true))
            .on_scroll(cx.listener(Self::wheel))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .child(code::Code(cx.entity()))
            .children(self.groups(window, cx, p))
            .child(self.scroll_bar(cx))
    }
}
