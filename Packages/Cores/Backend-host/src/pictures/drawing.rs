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
        // `sans-serif` stands for Arial, also on a system that does not have it,
        // and then no text is drawn.
        let installed = |name: &&str| {
            let mut families = fonts.faces().flat_map(|face| &face.families);
            families.any(|(family, _)| family == name)
        };
        let sans = ["Arial", "DejaVu Sans", "Liberation Sans", "Noto Sans"];
        if let Some(sans) = sans.into_iter().find(installed) {
            fonts.set_sans_serif_family(sans);
        }
        Arc::new(fonts)
    };
    FONTS.get_or_init(load).clone()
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
