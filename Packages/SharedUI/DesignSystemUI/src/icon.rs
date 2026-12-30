use crate::row;
use gpui::{App, Div, RenderImage, Rgba, Window, div, img, prelude::*, px, rgb};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

/// Draws a named platform symbol using the caller's appearance token.
pub trait IconSource: Sync {
    /// Draw on the UI thread, at the logical point size and backing pixel size.
    /// Return `None` if the platform cannot draw the symbol.
    fn symbol(&self, name: &str, tint: u32, points: u16, pixels: u16) -> Option<RenderImage>;
}

static SOURCE: OnceLock<&'static dyn IconSource> = OnceLock::new();

/// Call before the first frame. Later registrations are ignored.
pub fn set_icon_source(source: &'static dyn IconSource) {
    let _ = SOURCE.set(source);
}

const ICON_POINTS: u16 = 14;
type SymbolCache = BTreeMap<(&'static str, u32, u16, u16), Arc<RenderImage>>;

thread_local! {
    static SYMBOLS: RefCell<SymbolCache> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn icon_image(symbol: &'static str, tint: Rgba, scale: f32) -> Option<gpui::Img> {
    sized_icon_image(symbol, tint, scale, ICON_POINTS)
}

/// The square that a symbol takes when a view asks for it at `points`, on each system. A
/// symbol must be as easy to see as the text beside it, so none takes less than 16. A request
/// of 10 is a mark inside a badge or a checkbox, which has less room.
pub(crate) fn icon_square(points: u16) -> u16 {
    match points {
        10 => 12,
        _ => points.max(16),
    }
}

pub(crate) fn sized_icon_image(
    symbol: &'static str,
    tint: Rgba,
    scale: f32,
    point_size: u16,
) -> Option<gpui::Img> {
    let source = SOURCE.get()?;
    let color = u32::from(tint) >> 8;
    let point_size = icon_square(point_size);
    let points = f32::from(point_size);
    let pixels = (points * scale).round() as u16;
    let key = (symbol, color, point_size, pixels);
    let cached = SYMBOLS.with(|symbols| symbols.borrow().get(&key).cloned());
    let image = match cached {
        Some(image) => image,
        None => {
            let image = Arc::new(source.symbol(symbol, color, point_size, pixels)?);
            SYMBOLS.with(|symbols| symbols.borrow_mut().insert(key, image.clone()));
            image
        }
    };
    Some(img(image).w(px(points)).h(px(points)))
}

#[derive(IntoElement)]
pub struct Symbol {
    name: &'static str,
    tint: Rgba,
    points: u16,
}

impl Symbol {
    /// Draws the symbol larger or smaller than a standard control icon.
    pub fn points(mut self, points: u16) -> Self {
        self.points = points;
        self
    }
}

impl RenderOnce for Symbol {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        div().children(sized_icon_image(
            self.name,
            self.tint,
            window.scale_factor(),
            self.points,
        ))
    }
}

pub fn icon(name: &'static str, tint: Rgba) -> Symbol {
    Symbol {
        name,
        tint,
        points: ICON_POINTS,
    }
}

pub fn mark() -> Div {
    row()
        .justify_center()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(7.))
        .bg(rgb(0x3b2f88))
        .child(icon("arrow.triangle.branch", rgb(0xffffff)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct TestSource(Mutex<Vec<(u32, u16, u16)>>);

    impl IconSource for TestSource {
        fn symbol(&self, _: &str, tint: u32, points: u16, pixels: u16) -> Option<RenderImage> {
            let mut attempts = self.0.lock().unwrap();
            attempts.push((tint, points, pixels));
            (attempts.len() != 1).then(|| RenderImage::new(Vec::new()))
        }
    }

    #[test]
    fn retries_failures_and_caches_successes_by_tint_and_size() {
        static SOURCE: TestSource = TestSource(Mutex::new(Vec::new()));
        set_icon_source(&SOURCE);
        assert!(icon_image("fixture", rgb(0x123456), 1.).is_none());
        for (tint, scale) in [
            (0x123456, 1.),
            (0x123456, 1.),
            (0x123456, 2.),
            (0x654321, 1.),
        ] {
            assert!(icon_image("fixture", rgb(tint), scale).is_some());
        }
        assert!(sized_icon_image("fixture", rgb(0x123456), 1.4, 20).is_some());
        assert!(sized_icon_image("fixture", rgb(0x123456), 1.4, 20).is_some());
        assert_eq!(
            *SOURCE.0.lock().unwrap(),
            [
                (0x123456, 16, 16),
                (0x123456, 16, 16),
                (0x123456, 16, 32),
                (0x654321, 16, 16),
                (0x123456, 20, 28)
            ]
        );
    }
}
