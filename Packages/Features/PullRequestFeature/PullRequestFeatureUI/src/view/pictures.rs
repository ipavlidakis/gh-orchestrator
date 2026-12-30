//! The pictures of accounts. The viewer asks the host for them, and every part
//! that draws one reads this map. The initial stands in until one arrives.

mod shots;

pub(super) use shots::{Shot, Shots};

use gh_design_system::Palette;
use gpui::{Div, Image, div, prelude::*, px};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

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
