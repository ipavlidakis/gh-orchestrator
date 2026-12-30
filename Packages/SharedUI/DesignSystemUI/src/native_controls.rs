use gpui::{AnyElement, App, Bounds, FocusHandle, NativeView, Pixels, Rgba, Window};

use gh_presentation::menu::Menu;

/// Shows a menu below the anchor in window coordinates. An empty anchor is a
/// point, for a context menu. Completion runs once
/// with the selected ID, or `None` if dismissed or the window is unavailable.
pub trait MenuPort {
    fn show_menu(
        &self,
        model: &Menu,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        completion: Box<dyn FnOnce(Option<String>)>,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldKind {
    Text,
    Search,
}

pub struct TextFieldModel {
    pub kind: TextFieldKind,
    pub label: String,
    pub placeholder: String,
    pub value: String,
}

pub trait TextFieldPort {
    /// Mount once per window and retain the handle while rendering the field.
    /// The edit callback runs after the platform event, on the UI thread.
    fn mount_text_field(
        &self,
        model: &TextFieldModel,
        edited: Box<dyn Fn(String)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Box<dyn TextFieldHandle>>;
}

pub trait TextFieldHandle {
    /// Paint in a sized GPUI region. Content covering it must be transparent.
    /// Returns a new element for one frame: call this on each render, and do
    /// not paint the field twice in one frame.
    fn view(&self) -> AnyElement;

    /// The OS view behind the field, for a caller that must reserve keys from
    /// it. Only a field that hosts an OS view returns one. A field that GPUI
    /// draws gets those keys through normal key dispatch.
    fn native_view(&self) -> Option<NativeView> {
        None
    }

    fn focus_handle(&self) -> FocusHandle;

    /// Apply a new model value. Echoing the current edit preserves its caret.
    fn set_value(&self, value: &str);

    /// A field that is off shows its value and takes no edit.
    fn set_enabled(&self, enabled: bool, cx: &mut App);

    /// Fills the corners outside the rounded field. Clear corners show the window material.
    fn set_background(&self, color: Rgba);
}
