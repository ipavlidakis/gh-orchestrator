//! Draws an SVG, such as a badge, to pixels. It reads nothing else: a reference
//! to a file, an address or embedded data draws nothing.

use gh_backend::public_pictures::Picture;
use resvg::{tiny_skia, usvg};
use std::sync::{Arc, OnceLock};

/// Badges are small. A larger drawing costs more time than it is worth.
const BYTE_LIMIT: usize = 1 << 20;
const SIDE_LIMIT: f32 = 2048.;
/// Pixels for each point, for a dense screen.
const SCALE: f32 = 2.;

fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let load = || {
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_system_fonts();
        set_families(&mut fonts);
        Arc::new(fonts)
    };
    FONTS.get_or_init(load).clone()
}

/// `sans-serif`, `serif` and `monospace` stand for faces of Windows, also on a
/// system that does not have them, and then no text is drawn. Each takes the
/// first installed face of its list, else the first face that fits.
pub(super) fn set_families(fonts: &mut usvg::fontdb::Database) {
    let pick = |names: &[&str], monospaced: bool| {
        let families = || fonts.faces().flat_map(|face| &face.families);
        let listed = names
            .iter()
            .find(|&&name| families().any(|(family, _)| family == name));
        let fitting = fonts.faces().find(|face| face.monospaced == monospaced);
        let face = fitting.or_else(|| fonts.faces().next());
        let other = face.and_then(|face| face.families.first());
        listed
            .map(|&name| name.to_owned())
            .or_else(|| other.map(|(family, _)| family.clone()))
    };
    let sans = pick(
        &["Arial", "DejaVu Sans", "Liberation Sans", "Noto Sans"],
        false,
    );
    let serif = pick(
        &[
            "Times New Roman",
            "DejaVu Serif",
            "Liberation Serif",
            "Noto Serif",
        ],
        false,
    );
    let mono = pick(
        &[
            "Courier New",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Noto Sans Mono",
        ],
        true,
    );
    if let Some(sans) = sans {
        fonts.set_sans_serif_family(sans);
    }
    if let Some(serif) = serif {
        fonts.set_serif_family(serif);
    }
    if let Some(mono) = mono {
        fonts.set_monospace_family(mono);
    }
}

pub(super) fn png(bytes: &[u8]) -> Option<Picture> {
    if bytes.len() > BYTE_LIMIT {
        return None;
    }
    let options = usvg::Options {
        fontdb: fonts(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    let (width, height) = (size.width(), size.height());
    if width > SIDE_LIMIT || height > SIDE_LIMIT {
        return None;
    }
    let pixels = |side: f32| (side * SCALE).ceil().max(1.) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(pixels(width), pixels(height))?;
    let transform = tiny_skia::Transform::from_scale(SCALE, SCALE);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Some(Picture {
        png: pixmap.encode_png().ok()?,
        width: width.ceil() as u32,
        height: height.ceil() as u32,
    })
}
