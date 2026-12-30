//! Octicons for the systems that have no SF Symbols. The names stay the SF
//! Symbol names that the shared views use. macOS draws the real symbols.

use crate::IconSource;
use gpui::{DevicePixels, RenderImage, SvgRenderer, SvgSize, size};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// Each symbol name and its Octicon. `commit` and `link.external` are names of the macOS page.
macro_rules! octicons {
    ($($symbol:literal => $file:literal,)*) => {
        fn svg(symbol: &str) -> Option<&'static str> {
            Some(match symbol {
                $($symbol => include_str!(concat!("../octicons/", $file, "-16.svg")),)*
                _ => return None,
            })
        }

        /// Every name that has an icon.
        pub const SYMBOLS: &[&str] = &[$($symbol),*];
    };
}

octicons! {
    "arrow.clockwise" => "sync",
    "arrow.counterclockwise" => "undo",
    "arrow.triangle.branch" => "git-branch",
    "arrow.triangle.merge" => "git-merge",
    "arrow.triangle.pull" => "git-pull-request",
    "arrow.up.arrow.down" => "sort-desc",
    "arrow.up.right" => "arrow-up-right",
    "archivebox" => "archive",
    "arrowtriangle.down.fill" => "triangle-down",
    "arrowtriangle.right.fill" => "triangle-right",
    "bell" => "bell",
    "bubble.left" => "comment",
    "bubble.left.and.bubble.right" => "comment-discussion",
    "checklist" => "checklist",
    "checkmark" => "check",
    "checkmark.circle" => "check-circle",
    "chevron.down" => "chevron-down",
    "chevron.right" => "chevron-right",
    "chevron.up" => "chevron-up",
    "chevron.up.chevron.down" => "unfold",
    "circle" => "circle",
    "circle.dashed" => "issue-draft",
    "clock" => "clock",
    "clock.arrow.circlepath" => "history",
    "commit" => "git-commit",
    "doc" => "file",
    "doc.on.doc" => "copy",
    "ellipsis" => "kebab-horizontal",
    "ellipsis.circle" => "ellipsis-circle",
    "exclamationmark.circle" => "exclamation-circle",
    "exclamationmark.triangle" => "alert",
    "exclamationmark.triangle.fill" => "alert-fill",
    "eye.fill" => "eye",
    "face.smiling" => "smiley",
    "folder" => "file-directory",
    "forward.end" => "skip",
    "gearshape" => "gear",
    "line.3.horizontal.decrease" => "filter",
    "line.3.horizontal.decrease.circle.fill" => "filter-badge",
    "link.external" => "link-external",
    "list.bullet" => "list-unordered",
    "lock" => "lock",
    "lock.open" => "unlock",
    "magnifyingglass" => "search",
    "minus.circle" => "no-entry",
    "pencil" => "pencil",
    "person.2" => "people",
    "person.crop.circle" => "feed-person",
    "person.fill" => "person-fill",
    "plusminus" => "file-diff",
    "questionmark.circle" => "question",
    "sidebar.left" => "sidebar-collapse",
    "smallcircle.filled.circle" => "issue-opened",
    "tablecells" => "table",
    "waveform.path" => "pulse",
    "xmark" => "x",
    "xmark.circle" => "x-circle",
}

/// Register with `set_icon_source` before the first frame.
pub struct Octicons;

impl IconSource for Octicons {
    /// Octicons are drawn for a grid of 16, so they are sharp and large enough to read at that
    /// size. A request of 10 is a mark inside a badge or a checkbox, which has less room.
    fn square(&self, points: u16) -> u16 {
        match points {
            10 => 12,
            _ => points.max(16),
        }
    }

    fn symbol(&self, name: &str, tint: u32, points: u16, pixels: u16) -> Option<RenderImage> {
        if points == 0 || !(1..=256).contains(&pixels) {
            return None;
        }
        // The files have no colour of their own, so the root sets it.
        let fill = format!("<svg fill=\"#{:06x}\"", tint & 0xff_ffff);
        let tinted = svg(name)?.replacen("<svg", &fill, 1);
        let renderer = SvgRenderer::new(Arc::new(()));
        let parsed = renderer.parse_svg(tinted.as_bytes()).ok()?;
        let side = DevicePixels::from(u32::from(pixels));
        let image = renderer.render_parsed(&parsed, SvgSize::ExactSize(size(side, side)));
        Arc::into_inner(image.ok()?)
    }
}
