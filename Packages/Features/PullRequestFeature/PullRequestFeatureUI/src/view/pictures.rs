//! The pictures of accounts. The viewer asks the host for them, and every part
//! that draws one reads this map. The initial stands in until one arrives.

use gh_backend::public_pictures::Picture;
use gh_design_system::Palette;
use gpui::{Div, Image, ImageFormat, div, prelude::*, px};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

/// By address. The value is absent until the picture arrives.
pub(super) type Pictures = Rc<RefCell<BTreeMap<String, Option<Arc<Image>>>>>;

/// A round profile picture, or the initial of the name.
pub(super) fn face(
    pictures: &Pictures,
    name: &str,
    address: Option<&String>,
    size: f32,
    p: Palette,
) -> Div {
    let face = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_full()
        .bg(p.border)
        .text_size(px(11.))
        .text_color(p.secondary);
    match address.and_then(|address| pictures.borrow().get(address)?.clone()) {
        Some(image) => face.child(gpui::img(image).size(px(size)).rounded_full()),
        None => face.child(
            name.chars()
                .take(1)
                .flat_map(char::to_uppercase)
                .collect::<String>(),
        ),
    }
}

/// The decoded bytes that one viewer keeps for the pictures of bodies.
const KEPT: usize = 256 << 20;

/// A picture of a body. Its sizes are the points to draw it at.
#[derive(Clone)]
pub(super) enum Shot {
    Loading,
    Loaded {
        image: Arc<Image>,
        width: u32,
        height: u32,
        bytes: usize,
    },
    Failed,
}

/// The pictures of the bodies of one viewer. A view asks for one when it first
/// draws it, so a picture far down is not loaded before a reader gets there.
pub(super) struct Shots {
    viewer: u64,
    ask: fn(u64, &str),
    shown: RefCell<BTreeMap<String, Shot>>,
    /// The loaded ones, the oldest first.
    order: RefCell<VecDeque<String>>,
    /// Changes when a picture arrives, so that rows are measured again.
    arrived: Cell<u64>,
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
            shown: Default::default(),
            order: Default::default(),
            arrived: Default::default(),
        }
    }

    pub fn get(&self, address: &str) -> Shot {
        let known = self.shown.borrow().get(address).cloned();
        known.unwrap_or_else(|| {
            self.shown
                .borrow_mut()
                .insert(address.into(), Shot::Loading);
            (self.ask)(self.viewer, address);
            Shot::Loading
        })
    }

    pub fn arrived(&self) -> u64 {
        self.arrived.get()
    }

    /// Keeps a picture, and returns those that it pushes out. The caller frees
    /// their pixels.
    ///
    /// ponytail: the oldest goes first, also if it is in view; it is then asked
    /// again. Order by the last draw if a page ever holds more than the limit.
    pub fn set(&self, address: &str, picture: Option<Picture>) -> Vec<Arc<Image>> {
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
        let loaded = matches!(shot, Shot::Loaded { .. });
        self.shown.borrow_mut().insert(address.into(), shot);
        self.arrived.set(self.arrived.get() + 1);
        if loaded {
            self.order.borrow_mut().push_back(address.into());
        }
        let mut dropped = Vec::new();
        let size = |shot: &Shot| match shot {
            Shot::Loaded { bytes, .. } => *bytes,
            _ => 0,
        };
        let mut total: usize = self.shown.borrow().values().map(size).sum();
        while total > KEPT && self.order.borrow().len() > 1 {
            let Some(oldest) = self.order.borrow_mut().pop_front() else {
                break;
            };
            if let Some(shot) = self.shown.borrow_mut().remove(&oldest) {
                total -= size(&shot);
                if let Shot::Loaded { image, .. } = shot {
                    dropped.push(image);
                }
            }
        }
        dropped
    }
}
