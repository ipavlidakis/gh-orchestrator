use crate::NativeControls;
use gh_design_system::{
    BackTab, Tab, TextFieldHandle, TextFieldKind, TextFieldModel, TextFieldPort,
};
use gpui::{AnyElement, App, FocusHandle, Focusable, IntoElement, NativeView, Rgba, Window};
use std::ffi::c_void;
use std::ptr::{self, NonNull};

type Edited = Box<dyn Fn(String)>;

unsafe extern "C" {
    fn gh_design_field_create(
        search: bool,
        label: *const u8,
        label_len: usize,
        placeholder: *const u8,
        placeholder_len: usize,
        value: *const u8,
        value_len: usize,
        context: *mut c_void,
        edited: extern "C" fn(*mut c_void, *const u8, usize),
        dispose: extern "C" fn(*mut c_void),
        view: *mut *mut c_void,
    ) -> *mut c_void;
    fn gh_design_field_set(owner: *mut c_void, value: *const u8, len: usize);
    fn gh_design_field_set_enabled(owner: *mut c_void, enabled: bool);
    fn gh_design_field_set_background(owner: *mut c_void, red: f32, green: f32, blue: f32);
    fn gh_design_field_release(owner: *mut c_void);
}

extern "C" fn changed(context: *mut c_void, bytes: *const u8, len: usize) {
    // Swift supplies UTF-8 bytes for the duration of this call. For an empty
    // value the Swift array may have no base address.
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    if let Ok(value) = str::from_utf8(bytes) {
        let callback = unsafe { &*context.cast::<Edited>() };
        callback(value.to_owned());
    }
}

extern "C" fn dispose(context: *mut c_void) {
    // Ownership was transferred to the Swift binding during creation.
    drop(unsafe { Box::from_raw(context.cast::<Edited>()) });
}

struct Field {
    view: NativeView,
    focus: FocusHandle,
    owner: NonNull<c_void>,
}

impl Drop for Field {
    fn drop(&mut self) {
        unsafe { gh_design_field_release(self.owner.as_ptr()) };
    }
}

impl TextFieldHandle for Field {
    fn view(&self) -> AnyElement {
        self.view.clone().into_any_element()
    }

    fn native_view(&self) -> Option<NativeView> {
        Some(self.view.clone())
    }

    fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn set_value(&self, value: &str) {
        unsafe { gh_design_field_set(self.owner.as_ptr(), value.as_ptr(), value.len()) };
    }

    fn set_enabled(&self, enabled: bool, _: &mut App) {
        unsafe { gh_design_field_set_enabled(self.owner.as_ptr(), enabled) };
    }

    fn set_background(&self, color: Rgba) {
        unsafe {
            gh_design_field_set_background(self.owner.as_ptr(), color.r, color.g, color.b);
        }
    }
}

impl TextFieldPort for NativeControls {
    fn mount_text_field(
        &self,
        model: &TextFieldModel,
        edited: Edited,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Box<dyn TextFieldHandle>> {
        let mut view = ptr::null_mut();
        // The binding owns the callback and retains the unattached AppKit field.
        let owner = unsafe {
            gh_design_field_create(
                model.kind == TextFieldKind::Search,
                model.label.as_ptr(),
                model.label.len(),
                model.placeholder.as_ptr(),
                model.placeholder.len(),
                model.value.as_ptr(),
                model.value.len(),
                Box::into_raw(Box::new(edited)).cast(),
                changed,
                dispose,
                &mut view,
            )
        };
        let owner = NonNull::new(owner)?;
        let native =
            NonNull::new(view).and_then(|view| unsafe { NativeView::new(view, window, cx).ok() });
        let Some(view) = native else {
            unsafe { gh_design_field_release(owner.as_ptr()) };
            return None;
        };
        let focus = view.focus_handle(cx).tab_stop(true);
        view.reserve_action::<Tab>();
        view.reserve_action::<BackTab>();
        Some(Box::new(Field { view, focus, owner }))
    }
}
