use gh_design_system::{BackTab, Tab};
use gpui::{App, Focusable, NativeView, Window};
use std::ffi::{CString, c_char, c_void};
use std::ptr::NonNull;

unsafe extern "C" {
    fn gh_macos_settings_sidebar_create() -> *mut c_void;
    fn gh_macos_settings_sidebar_update(view: *mut c_void, pane: isize, version: *const c_char);
    fn gh_macos_settings_sidebar_release(view: *mut c_void);
}

pub struct MountedSettingsSidebar {
    view: NativeView,
    native: NonNull<c_void>,
}

impl MountedSettingsSidebar {
    pub fn new(window: &mut Window, cx: &mut App) -> Option<Self> {
        // Swift transfers one retain on a new, unattached NSView.
        let native = NonNull::new(unsafe { gh_macos_settings_sidebar_create() })?;
        let Ok(view) = (unsafe { NativeView::new(native, window, cx) }) else {
            unsafe { gh_macos_settings_sidebar_release(native.as_ptr()) };
            return None;
        };
        view.focus_handle(cx).tab_stop(true);
        view.reserve_action::<Tab>();
        view.reserve_action::<BackTab>();
        Some(Self { view, native })
    }

    pub fn view(&self) -> NativeView {
        self.view.clone()
    }

    pub fn update(&self, pane: isize, version: &str) {
        let version = CString::new(version).unwrap_or_default();
        unsafe { gh_macos_settings_sidebar_update(self.native.as_ptr(), pane, version.as_ptr()) };
    }
}

impl Drop for MountedSettingsSidebar {
    fn drop(&mut self) {
        unsafe { gh_macos_settings_sidebar_release(self.native.as_ptr()) };
    }
}
