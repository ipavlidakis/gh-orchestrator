//! Trial: all file diffs in one native scroll. The diff settings menu of a build with the
//! `native-diff-trial` feature changes between this view and the web view.
//! `PLAN-gpui-redesign.md` records the trial.

mod cards;
mod code;
mod columns;
mod headers;
mod highlight;
mod line;
mod lines;
mod paint;
mod pointer;
mod scroll_bar;
mod styles;
mod text;
mod theme;
mod viewed;

use super::Viewer;
use crate::{commands::handle, state::State};
use gpui::{
    Bounds, Context, Entity, FocusHandle, KeyDownEvent, Pixels, Role, ScrollEvent, SharedString,
    Task, Window, div, prelude::*, px,
};
use pull_request_feature_core::{
    document,
    native_diff::{FileDiff, Layout},
};
use rune_highlights::Lang;
use std::{collections::BTreeMap, sync::Arc, time::SystemTime};
use styles::Styles;
use theme::Theme;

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

struct Parsed {
    /// The value is absent if GitHub sent no text or the text is not a patch.
    diff: Option<(Arc<FileDiff>, Arc<Layout>)>,
    unavailable: Option<SharedString>,
    lang: Lang,
    /// The horizontal scroll position in points.
    left: f32,
}

/// The first frames that showed code, for the measurements.
#[derive(Clone, Copy, Debug, Default)]
pub struct Marks {
    pub line: Option<SystemTime>,
    pub color: Option<SystemTime>,
}

/// The path, the text, and the reason for a missing text.
type Patch = (SharedString, Option<String>, Option<SharedString>);

/// The version and order of the files, the permissions, and the numbers of files and patches.
type Stamp = (u64, u64, [bool; 3], [usize; 2]);

pub struct NativeDiff {
    viewer: u64,
    focus: FocusHandle,
    files: Vec<File>,
    /// The top of each file, then the end of the last one.
    tops: Vec<f64>,
    parsed: BTreeMap<SharedString, Parsed>,
    parsing: Vec<Task<()>>,
    received: ((u64, u64), usize),
    stamp: Option<Stamp>,
    /// Shows the old file beside the new one.
    split: bool,
    allows_viewed: bool,
    allows_comments: bool,
    navigation: u64,
    scroll: f64,
    bounds: Bounds<Pixels>,
    visible_file: Option<SharedString>,
    styles: Styles,
    bar: scroll_bar::ScrollBar,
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
    /// The native document, or nothing if the web view shows the files.
    pub(super) fn native_document(&mut self, cx: &mut Context<Self>) -> Option<Entity<NativeDiff>> {
        if !self.shows_native_diff {
            return None;
        }
        let id = self.id;
        let view = self
            .native_diff
            .get_or_insert_with(|| cx.new(|cx| NativeDiff::new(id, cx)))
            .clone();
        view.update(cx, |view, cx| {
            view.set_split(self.style == "split");
            view.sync(&self.state, &self.sidebar.paths, self.sidebar.epoch(), cx);
        });
        Some(view)
    }
}

impl NativeDiff {
    fn new(viewer: u64, cx: &mut Context<Self>) -> Self {
        Self {
            viewer,
            focus: cx.focus_handle().tab_stop(true),
            files: Vec::new(),
            tops: vec![TOP],
            parsed: BTreeMap::new(),
            parsing: Vec::new(),
            received: ((0, 0), 0),
            stamp: None,
            split: false,
            allows_viewed: false,
            allows_comments: false,
            navigation: 0,
            scroll: 0.,
            bounds: Bounds::default(),
            visible_file: None,
            styles: Styles::default(),
            bar: scroll_bar::ScrollBar::default(),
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
        let can_comment = document::can_comment(state);
        let allowed = [
            state.file_viewed_available(),
            can_comment,
            can_comment && state.file_actions_available(),
        ];
        let sizes = [paths.len(), state.patches.len()];
        let stamp = (state.files_version, order, allowed, sizes);
        if self.stamp == Some(stamp) && self.navigation == state.navigation {
            return;
        }
        self.stamp = Some(stamp);
        [self.allows_viewed, _, self.allows_comments] = allowed;
        let epochs = (state.file_data_epoch, state.patch_data_epoch);
        if self.received.0 != epochs || self.received.1 > state.patches.len() {
            self.received = (epochs, 0);
            self.parsing.clear();
            (self.lines, self.text) = (None, None);
        }
        if self.received.1 < state.patches.len() {
            let patches: Vec<_> = state.patches[self.received.1..]
                .iter()
                .map(|patch| {
                    let reason = patch.unavailable.as_ref().map(SharedString::from);
                    (
                        SharedString::from(&patch.filename),
                        patch.patch.clone(),
                        reason,
                    )
                })
                .collect();
            self.received.1 = state.patches.len();
            self.parse(patches, cx);
        }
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
                empty: empty.into(),
                body: Body::Message(empty.into()),
                slots: Vec::new(),
            })
        });
        let files = files.collect();
        self.sync_cards(state, paths, cx);
        self.arrange(|view| view.files = files);
        if self.navigation != state.navigation {
            self.navigation = state.navigation;
            let target = state.selected.as_ref();
            let target = target.and_then(|selected| self.file(&selected.path));
            if let Some(index) = target {
                self.scroll = self.tops[index];
            }
        }
        self.report_visible_file(cx);
        cx.notify();
    }

    /// Puts the lines in one or two columns, and keeps the line at the top of the view.
    fn set_split(&mut self, split: bool) {
        if self.split == split {
            return;
        }
        let top = self.file_at(self.scroll).and_then(|index| {
            let place = self.files[index].place(self.scroll - self.tops[index]);
            let (Body::Diff(diff, layout), cards::Place::Line(y)) =
                (&self.files[index].body, place)
            else {
                return None;
            };
            let line = (y > 0.).then(|| layout.nearest(y as f32))?;
            let address = layout
                .address(diff, line, 0)
                .or(layout.address(diff, line, 1))?;
            Some((index, address, y - f64::from(layout.top(line))))
        });
        self.split = split;
        self.text = None;
        // The cards have another width, so the next frame measures them again.
        self.cards.width = 0.;
        self.arrange(|view| {
            for parsed in view.parsed.values_mut() {
                parsed.left = 0.;
                if let Some((diff, layout)) = &mut parsed.diff {
                    *layout = Arc::new(Layout::new(diff, split));
                }
            }
        });
        if let Some((index, (side, number), rest)) = top
            && let Body::Diff(diff, layout) = &self.files[index].body
            && let Some(line) = layout.line_of(diff, side, number)
        {
            self.scroll += self.line_y(index, layout.top(line)) - HEADER + rest;
        }
    }

    fn parse(&mut self, patches: Vec<Patch>, cx: &mut Context<Self>) {
        let split = self.split;
        let work = cx.background_spawn(async move {
            let read = |(path, patch, unavailable): Patch| {
                let diff = patch.and_then(|patch| FileDiff::parse(&patch)).map(|diff| {
                    let layout = Layout::new(&diff, split);
                    (Arc::new(diff), Arc::new(layout))
                });
                let lang = highlight::language(&path);
                (
                    path,
                    Parsed {
                        diff,
                        unavailable,
                        lang,
                        left: 0.,
                    },
                )
            };
            patches.into_iter().map(read).collect::<Vec<_>>()
        });
        self.parsing.push(cx.spawn(async move |view, cx| {
            let mut parsed = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.split != split {
                    for (diff, layout) in parsed.iter_mut().filter_map(|(_, one)| one.diff.as_mut())
                    {
                        *layout = Arc::new(Layout::new(diff, view.split));
                    }
                }
                for (path, _) in &parsed {
                    view.styles.remove(path);
                }
                view.arrange(|view| view.parsed.extend(parsed));
                cx.notify();
            });
        }));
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
                )
            });
        change(self);
        self.pointer.hover = None;
        self.tops.clear();
        let mut top = TOP;
        for file in &mut self.files {
            file.body = match self.parsed.get(&file.path) {
                Some(Parsed {
                    diff: Some((diff, layout)),
                    ..
                }) => Body::Diff(diff.clone(), layout.clone()),
                Some(parsed) => {
                    Body::Message(parsed.unavailable.clone().unwrap_or(file.empty.clone()))
                }
                None => Body::Message("Loading the diff…".into()),
            };
            file.slots = match self.parsed.contains_key(&file.path) {
                true => self.cards.slots(&file.path, &file.body),
                false => Vec::new(),
            };
            self.tops.push(top);
            top += HEADER + file.height() + FILE_GAP;
        }
        self.tops.push(top);
        if let Some((path, place)) = anchor
            && let Some(index) = self.file(&path)
        {
            self.scroll = self.tops[index] + self.files[index].position(&place);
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
        let end = self.height() - f64::from(self.bounds.size.height);
        let scroll = scroll.min(end).max(0.);
        if scroll != self.scroll {
            self.scroll = scroll;
            self.pointer.hover = None;
            self.bar.moved(cx);
            cx.notify();
            self.cards_move(cx);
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
        if delta.x.abs() > delta.y.abs() {
            let y = self.scroll + f64::from(event.position.y - self.bounds.origin.y);
            let width = f32::from(self.bounds.size.width);
            if let Some(index) = self.file_at(y)
                && let Some(parsed) = self.parsed.get_mut(&self.files[index].path)
                && let Some((diff, layout)) = &parsed.diff
            {
                let end = columns::Columns::new(diff, layout, width).end(diff);
                parsed.left = (parsed.left - f32::from(delta.x)).min(end).max(0.);
                cx.notify();
            }
        } else {
            self.scroll_to(self.scroll - f64::from(delta.y), cx);
        }
        cx.stop_propagation();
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
        if self.theme.dark != dark {
            self.theme = Theme::new(dark);
        }
        div()
            .id("native-diff")
            .track_focus(&self.focus)
            .role(Role::ScrollView)
            .aria_label("Pull request file diffs")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(p.content)
            .on_scroll(cx.listener(Self::wheel))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .child(code::Code(cx.entity()))
            .children(self.cards(window, cx))
            .children(self.comment_button(p))
            .children(self.headers(window, p))
            .child(self.scroll_bar(cx))
    }
}
