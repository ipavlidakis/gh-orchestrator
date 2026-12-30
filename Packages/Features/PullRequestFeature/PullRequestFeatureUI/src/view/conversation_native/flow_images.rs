//! A paragraph with pictures. A picture takes its place from the size that the
//! element states, else from its own when it arrives.

use super::{
    super::pictures::Shot,
    ConversationView,
    model::{Picture, Piece},
    render::{Painter, key},
};
use gh_design_system::{radius, typography};
use gpui::{AnyElement, ObjectFit, Role, Window, div, prelude::*, px};
use pull_request_feature_core::html::Align;

/// The height of a picture whose size is not known yet.
const UNKNOWN: f32 = 24.;

/// The size to draw, where one can be said. A stated side keeps the shape of
/// the picture for the other.
pub(super) fn size(picture: &Picture, own: Option<(u32, u32)>) -> Option<(f32, f32)> {
    let side = |value: u32| value as f32;
    let own = own.filter(|(width, height)| *width > 0 && *height > 0);
    match (picture.width.map(side), picture.height.map(side), own) {
        (Some(width), Some(height), _) => Some((width, height)),
        (Some(width), None, Some((w, h))) => Some((width, width * side(h) / side(w))),
        (None, Some(height), Some((w, h))) => Some((height * side(w) / side(h), height)),
        (None, None, Some((w, h))) => Some((side(w), side(h))),
        _ => None,
    }
}

impl Painter<'_, '_> {
    pub(super) fn flow(&mut self, pieces: &[Piece], align: Option<Align>) -> AnyElement {
        let children: Vec<_> = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(index) => div()
                    .min_w_0()
                    .child(self.text(*index, None, false))
                    .into_any_element(),
                Piece::Image(index) => self.picture(*index),
            })
            .collect();
        let view = div()
            .flex()
            .flex_wrap()
            .items_end()
            .gap_1()
            .w_full()
            .min_w_0();
        match align {
            Some(Align::Center) => view.justify_center(),
            Some(Align::Right) => view.justify_end(),
            Some(Align::Left) | None => view,
        }
        .children(children)
        .into_any_element()
    }

    fn picture(&mut self, index: usize) -> AnyElement {
        let (card, p) = (self.card, self.p);
        let picture = &self.body.images[&index];
        let url = self.body.texts[index].links[0].1.clone();
        let shot = self.view.shots.get(&picture.source);
        let own = match &shot {
            Shot::Loaded { width, height, .. } => Some((*width, *height)),
            Shot::Loading | Shot::Failed => None,
        };
        let name = if picture.alt.is_empty() {
            "image"
        } else {
            &picture.alt
        };
        let focused = self.view.keyboard == Some((card, index, 0));
        let size = size(picture, own);
        let click = self
            .cx
            .listener(move |view: &mut ConversationView, _, _: &mut Window, cx| {
                // A drag across a picture selects the text around it.
                if view.selected_text().is_none() {
                    view.follow(card, &url, cx);
                }
            });
        let mut frame = div()
            .id(gpui::ElementId::NamedInteger(
                "conversation-picture".into(),
                key(card, index),
            ))
            .role(Role::Link)
            .aria_label(name.to_owned())
            .flex_none()
            .max_w_full()
            .rounded(px(radius::BUTTON))
            .cursor_pointer()
            .when(focused, |view| view.border_2().border_color(p.accent))
            .on_click(click);
        frame = match size {
            Some((width, height)) => {
                let mut frame = frame.w(px(width));
                frame.style().aspect_ratio = Some(width / height);
                frame
            }
            None => frame.h(px(UNKNOWN)),
        };
        match shot {
            Shot::Loaded { image, .. } => {
                frame.child(gpui::img(image).size_full().object_fit(ObjectFit::Contain))
            }
            // The name stands in the place of the picture.
            Shot::Loading | Shot::Failed => frame
                .overflow_hidden()
                .px_1()
                .bg(p.foreground.opacity(0.06))
                .text_size(px(typography::METADATA))
                .text_color(p.secondary)
                .child(name.to_owned()),
        }
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stated_side_keeps_the_shape_of_the_picture() {
        let picture = |width, height| Picture {
            source: String::new(),
            alt: String::new(),
            width,
            height,
        };
        let own = Some((200, 100));
        assert_eq!(size(&picture(None, None), None), None);
        assert_eq!(size(&picture(None, None), own), Some((200., 100.)));
        assert_eq!(size(&picture(Some(50), None), own), Some((50., 25.)));
        assert_eq!(size(&picture(None, Some(50)), own), Some((100., 50.)));
        assert_eq!(size(&picture(Some(10), Some(20)), None), Some((10., 20.)));
        assert_eq!(size(&picture(Some(10), None), None), None);
    }
}
