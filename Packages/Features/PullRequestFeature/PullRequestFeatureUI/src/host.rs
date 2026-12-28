use gpui::{Bounds, Pixels, Window};
use serde_json::Value;

#[cfg(feature = "native-diff-trial")]
pub type MountCard = fn(
    (u64, &str, bool),
    f32,
    &mut Option<gpui::NativeView>,
    &mut Window,
    &mut gpui::App,
) -> Option<f32>;

#[cfg(feature = "native-diff-trial")]
pub type DrawCard = fn(u64, &str, [f32; 2], f32) -> Option<std::sync::Arc<gpui::RenderImage>>;

/// Native presentation services for the viewer. The host receives documents
/// and layout coordinates, and the app routes its validated callbacks.
#[derive(Clone, Copy)]
pub struct NativeHost {
    pub supports_toolbar_glass: fn(u64) -> bool,
    pub layout_toolbar_glass: fn(u64, bool, Option<Bounds<Pixels>>, u8),
    pub draw_toolbar_outline: fn(u64, bool, u8, u32),
    pub layout: fn(&Window, u64, i32, Bounds<Pixels>),
    pub document: fn(&Window, u64, i32, u64, &Value),
    pub review_sheet: fn(u64, &Value),
    pub layout_file_footer: fn(u64, Bounds<Pixels>, &Value),
    pub focus: fn(&Window, u64, i32, bool) -> bool,
    pub focus_footer: fn(u64, bool),
    pub focus_native: fn(&Window),
    pub hide_file_footer: fn(u64),
    pub retire_file_document: fn(u64, u64),
    pub digest: fn(&str) -> Option<String>,
    pub relative_time: fn(f64) -> String,
    pub thread_title: fn(&str) -> String,
    /// Speaks a message with the active assistive technology.
    pub announce: fn(&str),
    /// Takes the comment cards of a file document.
    #[cfg(feature = "native-diff-trial")]
    pub cards: fn(u64, u64, &Value),
    /// Fills in the view of a card and measures it. The card is a viewer, an identifier, and
    /// whether it belongs to the whole file.
    #[cfg(feature = "native-diff-trial")]
    pub card: MountCard,
    /// Draws a card of a size in points for a display scale.
    #[cfg(feature = "native-diff-trial")]
    pub draw_card: DrawCard,
    #[cfg(feature = "native-diff-trial")]
    pub drop_card: fn(u64, &str),
    /// Loads one public profile image and reports it as an `avatar` event.
    pub load_avatar: fn(u64, &str),
}
