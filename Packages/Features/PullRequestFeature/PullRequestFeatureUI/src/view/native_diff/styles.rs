//! The styled parts of the visible hunks, and the background tasks that make them.
use super::{NativeDiff, highlight, highlight::RowStyle};
use gpui::{AppContext, Context, SharedString, Task};
use pull_request_feature_core::native_diff::FileDiff;
use rune_highlights::Lang;
use std::{collections::BTreeMap, sync::Arc};

/// Parts that stay in memory after they leave the view.
const LIMIT: usize = 32;

/// A file and the first row of the part.
type Key = (SharedString, usize);

enum Part {
    Loading(#[expect(dead_code, reason = "dropping the task cancels it")] Task<()>),
    Ready(Arc<Vec<RowStyle>>),
}

#[derive(Default)]
pub(super) struct Styles {
    parts: BTreeMap<Key, Part>,
    /// The parts of the current frame.
    needed: Vec<Key>,
}

impl Styles {
    pub fn remove(&mut self, path: &SharedString) {
        self.parts.retain(|(file, _), _| file != path);
    }

    pub fn row(&self, path: &SharedString, start: usize, row: usize) -> Option<&RowStyle> {
        match self.parts.get(&(path.clone(), start))? {
            Part::Ready(rows) => rows.get(row - start),
            Part::Loading(_) => None,
        }
    }

    pub fn begin_frame(&mut self) {
        self.needed.clear();
    }

    /// Cancels work for parts that are no longer near the view, and drops old parts.
    pub fn end_frame(&mut self) {
        let (parts, needed) = (&mut self.parts, &self.needed);
        parts.retain(|key, part| matches!(part, Part::Ready(_)) || needed.contains(key));
        if parts.len() > LIMIT {
            parts.retain(|key, _| needed.contains(key));
        }
    }

    /// Asks for the parts of a hunk that contain the rows.
    pub fn request(
        &mut self,
        (path, lang): (&SharedString, Lang),
        diff: &Arc<FileDiff>,
        hunk: usize,
        rows: impl Iterator<Item = usize>,
        cx: &mut Context<NativeDiff>,
    ) {
        let all = diff.hunks[hunk].rows.clone();
        let mut last = None;
        for start in rows.map(|row| part_start(all.start, row)) {
            let key = (path.clone(), start);
            if last == Some(start) || self.needed.contains(&key) {
                continue;
            }
            last = Some(start);
            let chunk = start..(start + highlight::CHUNK).min(all.end);
            self.needed.push(key.clone());
            if self.parts.contains_key(&key) {
                continue;
            }
            let diff = diff.clone();
            let work =
                cx.background_spawn(
                    async move { highlight::style_or_plain(&diff, hunk, chunk, lang) },
                );
            let ready = key.clone();
            let task = cx.spawn(async move |view, cx| {
                let rows = Arc::new(work.await);
                let _ = view.update(cx, |view, cx| {
                    view.styles.parts.insert(ready, Part::Ready(rows));
                    cx.notify();
                });
            });
            self.parts.insert(key, Part::Loading(task));
        }
    }
}

pub(super) fn part_start(hunk: usize, row: usize) -> usize {
    hunk + (row - hunk) / highlight::CHUNK * highlight::CHUNK
}
