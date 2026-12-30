//! The pictures of the bodies of one viewer, and the memory that they take.

use gh_backend::public_pictures::Picture;
use gpui::{App, Image, ImageFormat, Window};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::Arc,
};

#[cfg(test)]
mod tests;

/// The decoded bytes that one viewer keeps for the pictures of bodies.
const KEPT: usize = 256 << 20;

/// A picture of a body. Its sizes are the points to draw it at.
#[derive(Clone)]
pub(in super::super) enum Shot {
    Loading,
    Loaded {
        image: Arc<Image>,
        width: u32,
        height: u32,
        bytes: usize,
    },
    /// It could not be read, or it does not fit beside what is in view.
    Failed,
}

impl Shot {
    fn bytes(&self) -> usize {
        match self {
            Shot::Loaded { bytes, .. } => *bytes,
            Shot::Loading | Shot::Failed => 0,
        }
    }
}

struct Entry {
    shot: Shot,
    /// The last frame that drew it.
    drawn: u64,
}

/// A view asks for a picture when it first draws it, so a picture far down is
/// not loaded before a reader gets there.
pub(in super::super) struct Shots {
    viewer: u64,
    ask: fn(u64, &str),
    limit: usize,
    shown: RefCell<BTreeMap<String, Entry>>,
    frame: Cell<u64>,
    /// Changes when a picture arrives, so that rows are measured again.
    arrived: Cell<u64>,
    /// Pushed out, and not freed yet.
    gone: RefCell<Vec<Arc<Image>>>,
}

impl Default for Shots {
    fn default() -> Self {
        Self::new(0, |_, _| {})
    }
}

impl Shots {
    pub fn new(viewer: u64, ask: fn(u64, &str)) -> Self {
        Self {
            viewer,
            ask,
            limit: KEPT,
            shown: Default::default(),
            frame: Default::default(),
            arrived: Default::default(),
            gone: Default::default(),
        }
    }

    /// The viewer draws again. It calls this before its rows ask.
    pub fn next_frame(&self) {
        self.frame.set(self.frame.get() + 1);
    }

    pub fn get(&self, address: &str) -> Shot {
        let drawn = self.frame.get();
        if let Some(entry) = self.shown.borrow_mut().get_mut(address) {
            entry.drawn = drawn;
            return entry.shot.clone();
        }
        let shot = Shot::Loading;
        let entry = Entry { shot, drawn };
        self.shown.borrow_mut().insert(address.into(), entry);
        (self.ask)(self.viewer, address);
        Shot::Loading
    }

    pub fn arrived(&self) -> u64 {
        self.arrived.get()
    }

    /// Keeps a picture. What the last frame drew stays, so a view with more
    /// than the limit does not ask for its pictures again and again. The
    /// others go, the longest unseen first.
    pub fn set(&self, address: &str, picture: Option<Picture>) {
        let shot = picture.map_or(Shot::Failed, |picture| {
            // The header of a PNG holds its pixel sizes.
            let side = |at: usize| {
                let bytes = picture.png.get(at..at + 4).and_then(|b| b.try_into().ok());
                bytes.map_or(0, u32::from_be_bytes) as usize
            };
            Shot::Loaded {
                bytes: side(16).saturating_mul(side(20)).saturating_mul(4),
                image: Arc::new(Image::from_bytes(ImageFormat::Png, picture.png)),
                width: picture.width,
                height: picture.height,
            }
        });
        let now = self.frame.get();
        let mut shown = self.shown.borrow_mut();
        let Some(drawn) = shown.get(address).map(|entry| entry.drawn) else {
            return;
        };
        self.arrived.set(self.arrived.get() + 1);
        let in_view: usize = shown
            .values()
            .filter(|entry| entry.drawn == now)
            .map(|entry| entry.shot.bytes())
            .sum();
        if in_view.saturating_add(shot.bytes()) > self.limit {
            if drawn == now {
                // Its name and link stand in its place.
                let shot = Shot::Failed;
                shown.insert(address.into(), Entry { shot, drawn });
            } else {
                // Out of view: it is asked again when a reader gets there.
                shown.remove(address);
            }
            return;
        }
        let mut total: usize = shown.values().map(|entry| entry.shot.bytes()).sum();
        while total + shot.bytes() > self.limit {
            let oldest = shown
                .iter()
                .filter(|(_, entry)| entry.drawn != now && entry.shot.bytes() > 0)
                .min_by_key(|(_, entry)| entry.drawn)
                .map(|(address, _)| address.clone());
            let Some(entry) = oldest.and_then(|address| shown.remove(&address)) else {
                break;
            };
            total -= entry.shot.bytes();
            if let Shot::Loaded { image, .. } = entry.shot {
                self.gone.borrow_mut().push(image);
            }
        }
        shown.insert(address.into(), Entry { shot, drawn });
    }

    /// Frees what was pushed out, also from the textures of the window.
    pub fn free(&self, window: &mut Window, cx: &mut App) {
        for image in self.gone.take() {
            // A shown picture is decoded, so this starts no load.
            if let Some(render) = image.clone().get_render_image(window, cx) {
                cx.drop_image(render, Some(window));
            }
            image.remove_asset(cx);
        }
    }

    /// Frees all when the viewer goes away. The textures go with its window.
    pub fn release(&self, cx: &mut App) {
        let entries = std::mem::take(&mut *self.shown.borrow_mut());
        let loaded = entries.into_values().filter_map(|entry| match entry.shot {
            Shot::Loaded { image, .. } => Some(image),
            Shot::Loading | Shot::Failed => None,
        });
        for image in loaded.chain(self.gone.take()) {
            image.remove_asset(cx);
        }
    }
}
