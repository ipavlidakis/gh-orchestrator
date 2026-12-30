use crate::NativeControls;
use gh_design_system::MenuPort;
use gh_presentation::menu::{Menu, MenuEntry};
use gpui::{App, Bounds, Pixels, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::json;
use std::ffi::c_void;

type Completion = Box<dyn FnOnce(Option<String>)>;

struct Tracking {
    ids: Vec<Option<String>>,
    completion: Completion,
}

unsafe extern "C" {
    fn gh_design_menu_show(
        view: *mut c_void,
        x: f64,
        y: f64,
        data: *const u8,
        len: usize,
        context: *mut c_void,
        complete: extern "C" fn(*mut c_void, isize),
    );
}

extern "C" fn completed(context: *mut c_void, index: isize) {
    // Swift completes each request once, including cancellation or decode failure.
    let Tracking { ids, completion } = *unsafe { Box::from_raw(context.cast()) };
    let choice = usize::try_from(index)
        .ok()
        .and_then(|index| ids.get(index))
        .cloned()
        .flatten();
    completion(choice);
}

impl MenuPort for NativeControls {
    fn show_menu(
        &self,
        model: &Menu,
        anchor: Bounds<Pixels>,
        window: &mut Window,
        _: &mut App,
        completion: Completion,
    ) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            completion(None);
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            completion(None);
            return;
        };
        let mut ids = Vec::with_capacity(model.entries.len());
        let entries: Vec<_> = model
            .entries
            .iter()
            .map(|entry| {
                ids.push(match entry {
                    MenuEntry::Item(item) if item.enabled => Some(item.id.clone()),
                    _ => None,
                });
                match entry {
                    MenuEntry::Separator => json!({"kind": "separator"}),
                    MenuEntry::Section(title) => json!({"kind": "section", "title": title}),
                    MenuEntry::Item(item) => json!({
                        "kind": "item",
                        "title": item.title,
                        "enabled": item.enabled,
                        "checked": item.checked,
                        "shortcut": item.shortcut.as_ref().map(|shortcut| json!({
                            "key": shortcut.key,
                            "command": shortcut.command,
                            "shift": shortcut.shift,
                            "option": shortcut.option,
                            "control": shortcut.control
                        })),
                    }),
                }
            })
            .collect();
        let data = json!({"title": model.title, "entries": entries}).to_string();
        let tracking = Box::new(Tracking { ids, completion });
        // Swift copies the bytes and weakly holds the view before scheduling tracking.
        unsafe {
            gh_design_menu_show(
                handle.ns_view.as_ptr(),
                f64::from(f32::from(anchor.origin.x)),
                f64::from(f32::from(anchor.bottom())),
                data.as_ptr(),
                data.len(),
                Box::into_raw(tracking).cast(),
                completed,
            );
        }
    }
}
