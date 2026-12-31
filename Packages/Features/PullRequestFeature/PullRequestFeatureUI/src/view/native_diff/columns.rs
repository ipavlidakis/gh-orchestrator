//! The columns of a file: one, or the old file beside the new one.
use super::{INSET, NativeDiff};
use gh_design_system::family;
use gpui::{App, Result, font};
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
    match measured(cx) {
        Ok(advance) => {
            let _ = MEASURED.set(advance);
        }
        // The columns then use the SF Mono value and may not line up.
        Err(error) => eprintln!("the code face could not be measured: {error:#}"),
    }
}
fn measured(cx: &App) -> Result<f32> {
    let text = cx.text_system();
    let face = text.resolve_font(&font(family::monospace()));
    let size = text.advance(face, super::paint::FONT_SIZE, 'm')?;
    Ok(size.width.into())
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

/// The number of columns and the width of each one.
fn split_view(split: bool, view: f32) -> (usize, f32) {
    let all = view - 2. * f32::from(INSET);
    match split {
        true => (2, ((all - SPACE) / 2.).floor()),
        false => (1, all),
    }
}

/// Changes when the number of code columns that the view can show changes.
pub(super) fn wrap_step(split: bool, view: f32) -> i32 {
    ((split_view(split, view).1 - 2.) / advance()).floor() as i32
}

/// The layout of a diff. With the width of the view, long lines break inside their column.
pub(super) fn layout_of(diff: &FileDiff, split: bool, wrap: Option<f32>) -> Layout {
    let columns = wrap.map(|view| {
        let columns = Columns::sized(diff, split, view);
        // The code has one column of space on each side.
        ((columns.width - columns.gutter) / advance() - 2.).max(1.) as usize
    });
    Layout::with(diff, split, columns)
}

impl Columns {
    pub fn new(diff: &FileDiff, layout: &Layout, view: f32) -> Self {
        Self::sized(diff, layout.is_split(), view)
    }

    fn sized(diff: &FileDiff, split: bool, view: f32) -> Self {
        let digits = diff.largest_number.max(1).ilog10() + 1;
        let (count, width) = split_view(split, view);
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

#[cfg(test)]
mod tests {
    /// The path that Linux and Windows take. The test text system gives each
    /// character the same advance.
    #[gpui::test]
    fn the_advance_of_the_code_face_is_measured(cx: &mut gpui::TestAppContext) {
        let advance = cx.update(|cx| super::measured(cx)).unwrap();
        assert_eq!(advance, 7.8);
    }
}
