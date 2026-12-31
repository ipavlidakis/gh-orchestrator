//! Takes the patches of the files. A background task reads the text.
use super::{NativeDiff, highlight};
use crate::state::State;
use gh_backend::viewer::Patch;
use gpui::{AppContext, Bounds, Context, Pixels, SharedString};
use pull_request_feature_core::native_diff::{FileDiff, Layout, Reveals};
use rune_highlights::Lang;
use std::sync::Arc;

pub(super) struct Parsed {
    /// The value is absent if GitHub sent no text or the text is not a patch.
    pub diff: Option<(Arc<FileDiff>, Arc<Layout>)>,
    /// The patch without opened lines.
    pub base: Option<Arc<FileDiff>>,
    /// The opened lines that `diff` has, or nothing for the patch alone.
    pub applied: Option<Reveals>,
    /// The reason for a missing diff.
    pub unavailable: Option<SharedString>,
    pub lang: Lang,
    /// The horizontal scroll position in points.
    pub left: f32,
    /// The current text is not here yet, or it is different. The old text stays in the view, but
    /// nobody can comment on it, and a link does not lead to it.
    pub stale: bool,
}

impl Parsed {
    fn new(patch: &Patch, split: bool) -> Self {
        let text = patch.patch.as_deref();
        let diff = text.and_then(FileDiff::parse);
        let unreadable = text.is_some() && diff.is_none();
        let unavailable = patch.unavailable.as_ref().map(SharedString::from);
        let diff = diff.map(|diff| {
            let layout = Layout::new(&diff, split);
            (Arc::new(diff), Arc::new(layout))
        });
        Self {
            base: diff.as_ref().map(|(diff, _)| diff.clone()),
            applied: None,
            diff,
            unavailable: unavailable
                .or(unreadable.then(|| "The diff from GitHub could not be read".into())),
            lang: highlight::language(&patch.filename),
            left: 0.,
            stale: false,
        }
    }

    fn shows(&self, patch: &Patch) -> bool {
        let text = self.diff.as_ref().map(|(diff, _)| diff.text());
        text == patch.patch.as_deref()
            && self.unavailable.as_deref() == patch.unavailable.as_deref()
    }
}

impl NativeDiff {
    /// True if the view shows the current text of a file.
    pub(super) fn is_current(&self, path: &str) -> bool {
        self.parsed.get(path).is_some_and(|parsed| !parsed.stale)
    }

    pub(super) fn receive(&mut self, state: &State, cx: &mut Context<Self>) {
        let versions = [
            state.file_document,
            state.file_data_epoch,
            state.patch_data_epoch,
        ];
        if self.received.0 != versions || self.received.1 > state.patches.len() {
            self.received = (versions, 0);
            self.parsing.clear();
            (self.lines, self.text) = (None, None);
            for parsed in self.parsed.values_mut() {
                parsed.stale = true;
            }
        }
        let mut changed = Vec::new();
        for patch in &state.patches[self.received.1..] {
            match self.parsed.get_mut(patch.filename.as_str()) {
                Some(parsed) if parsed.shows(patch) => parsed.stale = false,
                _ => changed.push(patch.clone()),
            }
        }
        self.received.1 = state.patches.len();
        if !changed.is_empty() {
            self.parse(changed, cx);
        }
    }

    fn parse(&mut self, patches: Vec<Patch>, cx: &mut Context<Self>) {
        let split = self.split;
        let work = cx.background_spawn(async move {
            let read = |patch: Patch| {
                let parsed = Parsed::new(&patch, split);
                (SharedString::from(patch.filename), parsed)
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
                    // The selection counts the lines of the old text.
                    view.text.take_if(|text| text.path == *path);
                }
                let paths: Vec<_> = parsed.iter().map(|(path, _)| path.clone()).collect();
                view.arrange(|view| view.parsed.extend(parsed));
                for path in &paths {
                    view.expand(path);
                }
                view.reveal();
                cx.notify();
            });
        }));
    }

    /// Takes the bounds of the frame. The headers and the cards of this frame used the old ones,
    /// so a change needs one more frame.
    pub(super) fn resize(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        if self.bounds == bounds {
            return;
        }
        self.bounds = bounds;
        let width = f32::from(bounds.size.width);
        for parsed in self.parsed.values_mut().filter(|parsed| parsed.left > 0.) {
            if let Some((diff, layout)) = &parsed.diff {
                let end = super::columns::Columns::new(diff, layout, width).end(diff);
                parsed.left = parsed.left.min(end);
            }
        }
        let view = cx.entity();
        cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
    }
}
