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
type SymbolCache = BTreeMap<(&'static str, u32, u16), Option<Arc<RenderImage>>>;

thread_local! {
    static SYMBOLS: RefCell<SymbolCache> = const { RefCell::new(BTreeMap::new()) };
}

pub(crate) fn icon_image(symbol: &'static str, tint: Rgba, scale: f32) -> Option<gpui::Img> {
    let source = SOURCE.get()?;
    let color = u32::from(tint) >> 8;
    let points = f32::from(ICON_POINTS);
    let pixels = (points * scale).round() as u16;
    SYMBOLS
        .with(|symbols| {
            symbols
                .borrow_mut()
                .entry((symbol, color, pixels))
                .or_insert_with(|| {
                    source
                        .symbol(symbol, color, ICON_POINTS, pixels)
                        .map(Arc::new)
                })
                .clone()
        })
        .map(|symbol| img(symbol).w(px(points)).h(px(points)))
}

#[derive(IntoElement)]
pub struct Symbol {
    name: &'static str,
    tint: Rgba,
}

impl RenderOnce for Symbol {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        div().children(icon_image(self.name, self.tint, window.scale_factor()))
    }
}

pub fn icon(name: &'static str, tint: Rgba) -> Symbol {
    Symbol { name, tint }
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
