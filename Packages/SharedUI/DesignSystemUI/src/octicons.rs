//! Octicons for the systems that have no SF Symbols. The names stay the SF
//! Symbol names that the shared views use. macOS draws the real symbols.

use crate::IconSource;
use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, size};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// The number after each file is the size of the glyph that macOS draws for
/// the symbol, measured against the Octicon at the same point size. `commit`
/// and `link.external` have the size of the icons of the macOS page.
macro_rules! octicons {
    ($($symbol:literal => $file:literal $size:literal,)*) => {
        fn svg(symbol: &str) -> Option<&'static str> {
            Some(match symbol {
                $($symbol => include_str!(concat!("../octicons/", $file, "-16.svg")),)*
                _ => return None,
            })
        }

        fn glyph_size(symbol: &str) -> f32 {
            match symbol {
                $($symbol => $size,)*
                _ => 1.,
            }
        }

        /// Every name that has an icon.
        pub const SYMBOLS: &[&str] = &[$($symbol),*];
    };
}

octicons! {
    "arrow.clockwise" => "sync" 0.93,
    "arrow.counterclockwise" => "undo" 0.93,
    "arrow.triangle.branch" => "git-branch" 0.81,
    "arrow.triangle.merge" => "git-merge" 0.86,
    "arrow.triangle.pull" => "git-pull-request" 0.84,
    "arrow.up.arrow.down" => "sort-desc" 0.75,
    "arrow.up.right" => "arrow-up-right" 1.37,
    "archivebox" => "archive" 0.71,
    "arrowtriangle.down.fill" => "triangle-down" 1.64,
    "arrowtriangle.right.fill" => "triangle-right" 1.53,
    "bell" => "bell" 0.78,
    "bubble.left" => "comment" 0.86,
    "bubble.left.and.bubble.right" => "comment-discussion" 0.79,
    "checklist" => "checklist" 0.76,
    "checkmark" => "check" 0.93,
    "checkmark.circle" => "check-circle" 0.78,
    "chevron.down" => "chevron-down" 1.13,
    "chevron.right" => "chevron-right" 1.21,
    "chevron.up" => "chevron-up" 1.13,
    "chevron.up.chevron.down" => "unfold" 0.86,
    "circle" => "circle" 0.78,
    "circle.dashed" => "issue-draft" 0.78,
    "clock" => "clock" 0.78,
    "clock.arrow.circlepath" => "history" 0.84,
    "commit" => "git-commit" 1.00,
    "doc" => "file" 0.81,
    "doc.on.doc" => "copy" 0.80,
    "ellipsis" => "kebab-horizontal" 0.76,
    "ellipsis.circle" => "ellipsis-circle" 0.78,
    "exclamationmark.circle" => "exclamation-circle" 0.78,
    "exclamationmark.triangle" => "alert" 0.76,
    "exclamationmark.triangle.fill" => "alert-fill" 0.76,
    "eye.fill" => "eye" 0.82,
    "face.smiling" => "smiley" 0.78,
    "folder" => "file-directory" 0.76,
    "forward.end" => "skip" 0.69,
    "gearshape" => "gear" 0.81,
    "line.3.horizontal.decrease" => "filter" 0.72,
    "line.3.horizontal.decrease.circle.fill" => "filter-badge" 0.78,
    "link.external" => "link-external" 1.19,
    "list.bullet" => "list-unordered" 0.83,
    "lock" => "lock" 0.85,
    "lock.open" => "unlock" 0.78,
    "magnifyingglass" => "search" 0.90,
    "minus.circle" => "no-entry" 0.78,
    "pencil" => "pencil" 0.80,
    "person.2" => "people" 0.77,
    "person.crop.circle" => "feed-person" 0.78,
    "person.fill" => "person-fill" 0.88,
    "plusminus" => "file-diff" 0.74,
    "questionmark.circle" => "question" 0.78,
    "sidebar.left" => "sidebar-collapse" 0.74,
    "smallcircle.filled.circle" => "issue-opened" 0.78,
    "tablecells" => "table" 0.74,
    "waveform.path" => "pulse" 0.79,
    "xmark" => "x" 1.21,
    "xmark.circle" => "x-circle" 0.78,
}

/// Register with `set_icon_source` before the first frame.
pub struct Octicons;

impl IconSource for Octicons {
    fn symbol(&self, name: &str, tint: u32, points: u16, pixels: u16) -> Option<RenderImage> {
        if points == 0 || !(1..=256).contains(&pixels) {
            return None;
        }
        // The files have no colour of their own, so the root sets it.
        let fill = format!("<svg fill=\"#{:06x}\"", tint & 0xff_ffff);
        // A wider view box draws the glyph smaller in the same square.
        let side = 16. / glyph_size(name);
        let start = (16. - side) / 2.;
        let view = format!("viewBox=\"{start} {start} {side} {side}\"");
        let tinted =
            svg(name)?
                .replacen("<svg", &fill, 1)
                .replacen("viewBox=\"0 0 16 16\"", &view, 1);
        let renderer = SvgRenderer::new(Arc::new(()));
        let parsed = renderer.parse_svg(tinted.as_bytes()).ok()?;
        let side = DevicePixels::from(u32::from(pixels));
        let image = renderer.render_parsed(&parsed, SvgSize::ExactSize(size(side, side)));
        Arc::into_inner(image.ok()?)
    }
}
