//! The field behind the port that features use.

use super::TextField;
use crate::{TextFieldHandle, TextFieldModel, TextFieldPort};
use gpui::{AnyElement, App, AppContext, Entity, FocusHandle, IntoElement, Rgba, Window};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Fields that GPUI draws. The app calls `bind_text_field_keys` once.
pub struct GpuiControls;

struct Handle {
    field: Entity<TextField>,
    focus: FocusHandle,
    pending: Rc<RefCell<Option<String>>>,
    background: Rc<Cell<Option<Rgba>>>,
}

impl TextFieldHandle for Handle {
    fn view(&self) -> AnyElement {
        self.field.clone().into_any_element()
    }

    fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Shows at the next frame of the window.
    fn set_value(&self, value: &str) {
        *self.pending.borrow_mut() = Some(value.to_owned());
    }

    fn set_enabled(&self, enabled: bool, cx: &mut App) {
        self.field
            .update(cx, |field, cx| field.set_enabled(enabled, cx));
    }

    fn set_background(&self, color: Rgba) {
        self.background.set(Some(color));
    }
}

impl TextFieldPort for GpuiControls {
    fn mount_text_field(
        &self,
        model: &TextFieldModel,
        edited: Box<dyn Fn(String)>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<Box<dyn TextFieldHandle>> {
        let field = cx.new(|cx| TextField::new(model, edited, cx));
        let state = field.read(cx);
        let handle = Handle {
            focus: state.focus.clone(),
            pending: state.pending.clone(),
            background: state.background.clone(),
            field: field.clone(),
        };
        Some(Box::new(handle))
    }
}
