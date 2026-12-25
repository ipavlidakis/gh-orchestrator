use crate::row;
use gpui::{Div, RenderImage, Rgba, img, prelude::*, px, rgb};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

/// Draws the platform's named symbols. The application supplies it until the
/// native icon adapter exists.
pub trait IconSource: Sync {
    /// The symbol `name` tinted with the `0xRRGGBB` `color`, or `None` when the
    /// platform cannot draw it.
    fn symbol(&self, name: &str, color: u32) -> Option<RenderImage>;
}

static SOURCE: OnceLock<&'static dyn IconSource> = OnceLock::new();

/// Sets the source [`icon`] draws from. Call it before the first frame; later
/// calls are ignored.
pub fn set_icon_source(source: &'static dyn IconSource) {
    let _ = SOURCE.set(source);
}

type SymbolCache = BTreeMap<(&'static str, u32), Option<Arc<RenderImage>>>;

thread_local! {
    static SYMBOLS: RefCell<SymbolCache> = const { RefCell::new(BTreeMap::new()) };
}

pub fn icon(symbol: &'static str, tint: Rgba) -> Option<gpui::Img> {
    let source = SOURCE.get()?;
    let color = u32::from(tint) >> 8;
    SYMBOLS
        .with(|symbols| {
            symbols
                .borrow_mut()
                .entry((symbol, color))
                .or_insert_with(|| source.symbol(symbol, color).map(Arc::new))
                .clone()
        })
        .map(|symbol| img(symbol).w(px(14.)).h(px(14.)))
}

pub fn mark() -> Div {
    row()
        .justify_center()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(7.))
        .bg(rgb(0x3b2f88))
        .children(icon("arrow.triangle.branch", rgb(0xffffff)))
}
