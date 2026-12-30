//! The columns of a file: one, or the old file beside the new one.
use super::{INSET, NativeDiff};
use gh_design_system::family;
use gpui::{App, font};
use pull_request_feature_core::native_diff::{FileDiff, Layout};
use std::sync::OnceLock;

/// The advance of one SF Mono character at the font size.
const SF_MONO_ADVANCE: f32 = 8.036_133;
/// The advance of the monospace face of this system, if it is not SF Mono.
static MEASURED: OnceLock<f32> = OnceLock::new();

/// The advance of one code character. macOS keeps the pinned value of SF Mono.
pub(super) fn advance() -> f32 {
    MEASURED.get().copied().unwrap_or(SF_MONO_ADVANCE)
}

/// Measures the face that draws the code, once, before the first layout.
pub(super) fn measure(cx: &App) {
    if cfg!(target_os = "macos") {
        return;
    }
    let text = cx.text_system();
    let face = text.resolve_font(&font(family::monospace()));
    if let Ok(size) = text.advance(face, super::paint::FONT_SIZE, 'm') {
        let _ = MEASURED.set(size.width.into());
    }
}
/// The space between the old and the new file.
const SPACE: f32 = 16.;

#[derive(Clone, Copy)]
pub(super) struct Columns {
    pub count: usize,
    pub width: f32,
    /// The width of the numbers, with the two points between them and the code.
    pub gutter: f32,
}

impl Columns {
    pub fn new(diff: &FileDiff, layout: &Layout, view: f32) -> Self {
        let digits = diff.largest_number.max(1).ilog10() + 1;
        let all = view - 2. * f32::from(INSET);
        let (count, width) = match layout.is_split() {
            true => (2, ((all - SPACE) / 2.).floor()),
            false => (1, all),
        };
        Self {
            count,
            width,
            gutter: (digits + 3) as f32 * advance() + 2.,
        }
    }

    /// The left edge of a column in the view.
    pub fn x(&self, column: usize) -> f32 {
        f32::from(INSET) + column as f32 * (self.width + SPACE)
    }

    /// The column at a position in the view, and the position in this column.
    pub fn at(&self, x: f32) -> Option<(usize, f32)> {
        (0..self.count)
            .map(|column| (column, x - self.x(column)))
            .find(|(_, x)| (0. ..self.width).contains(x))
    }

    /// The horizontal scroll position that shows the end of the widest line.
    pub fn end(&self, diff: &FileDiff) -> f32 {
        (self.gutter + (diff.columns + 2) as f32 * advance() - self.width).max(0.)
    }
}

impl NativeDiff {
    pub(super) fn columns(&self, diff: &FileDiff, layout: &Layout) -> Columns {
        Columns::new(diff, layout, f32::from(self.bounds.size.width))
    }
}
