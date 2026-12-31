use super::view;
use raw_window_handle::HasWindowHandle;
use std::ffi::{CStr, CString, c_char, c_void};
use std::{cell::RefCell, rc::Rc};

unsafe extern "C" {
    fn gh_viewer_install(
        view: *mut c_void,
        id: u64,
        callback: unsafe extern "C" fn(u64, i32, u64, *const c_char),
    );
    fn gh_viewer_retire(view: *mut c_void, id: u64);
    fn gh_viewer_layout(view: *mut c_void, id: u64, section: i32, x: f64, y: f64, w: f64, h: f64);
    fn gh_viewer_document(
        view: *mut c_void,
        id: u64,
        section: i32,
        generation: u64,
        json: *const c_char,
    );
    fn gh_viewer_focus(view: *mut c_void, id: u64, section: i32, backwards: bool) -> bool;
    fn gh_viewer_layout_footer(id: u64, x: f64, y: f64, w: f64, h: f64, json: *const c_char);
    fn gh_viewer_hide_footer(id: u64);
    fn gh_viewer_focus_footer(id: u64, backwards: bool);
    fn gh_viewer_focus_native(view: *mut c_void);
    fn gh_viewer_web_conversation() -> bool;
    fn gh_viewer_digest(text: *const c_char, out: *mut u8);
    fn gh_viewer_relative_time(seconds: f64, out: *mut u8, capacity: usize);
    fn gh_viewer_thread_title(text: *const c_char, out: *mut u8, capacity: usize);
}

type Event = dyn Fn(u64, i32, u64, &str);

thread_local! {
    static EVENT: RefCell<Option<Rc<Event>>> = const { RefCell::new(None) };
}

pub fn install(
    window: &impl HasWindowHandle,
    id: u64,
    callback: impl Fn(u64, i32, u64, &str) + 'static,
) {
    EVENT.with(|slot| slot.replace(Some(Rc::new(callback))));
    unsafe { gh_viewer_install(view(window), id, event) };
}

unsafe extern "C" fn event(id: u64, section: i32, generation: u64, json: *const c_char) {
    if let Some(callback) = EVENT.with(|slot| slot.borrow().clone())
        && let Ok(payload) = unsafe { CStr::from_ptr(json) }.to_str()
    {
        callback(id, section, generation, payload);
    }
}

pub fn retire(window: &impl HasWindowHandle, id: u64) {
    unsafe { gh_viewer_retire(view(window), id) };
}

pub fn supports_toolbar_glass(id: u64) -> bool {
    unsafe extern "C" {
        fn gh_viewer_supports_toolbar_glass(id: u64) -> bool;
    }
    unsafe { gh_viewer_supports_toolbar_glass(id) }
}

pub fn layout_toolbar_glass(id: u64, leading: bool, frame: Option<[f64; 4]>, variant: u8) {
    unsafe extern "C" {
        fn gh_viewer_layout_toolbar_glass(
            id: u64,
            leading: bool,
            x: f64,
            y: f64,
            width: f64,
            height: f64,
            variant: u8,
        );
    }
    let [x, y, width, height] = frame.unwrap_or_default();
    unsafe { gh_viewer_layout_toolbar_glass(id, leading, x, y, width, height, variant) }
}

pub fn draw_toolbar_outline(id: u64, leading: bool, index: u8, rgba: u32) {
    unsafe extern "C" {
        fn gh_viewer_draw_toolbar_outline(id: u64, leading: bool, index: u8, rgba: u32);
    }
    unsafe { gh_viewer_draw_toolbar_outline(id, leading, index, rgba) }
}

pub fn announce(message: &str) {
    unsafe extern "C" {
        fn gh_viewer_announce(message: *const c_char);
    }
    if let Ok(message) = CString::new(message) {
        unsafe { gh_viewer_announce(message.as_ptr()) };
    }
}

pub fn layout(
    window: &impl HasWindowHandle,
    id: u64,
    section: i32,
    [x, y, width, height]: [f64; 4],
) {
    unsafe {
        gh_viewer_layout(view(window), id, section, x, y, width, height);
    }
}

pub fn document(
    window: &impl HasWindowHandle,
    id: u64,
    section: i32,
    generation: u64,
    value: &str,
) {
    if let Ok(payload) = CString::new(value) {
        unsafe { gh_viewer_document(view(window), id, section, generation, payload.as_ptr()) };
    }
}

pub fn review_sheet(id: u64, payload: &str) {
    unsafe extern "C" {
        fn gh_viewer_review_sheet(id: u64, payload: *const c_char);
    }
    if let Ok(payload) = CString::new(payload) {
        unsafe { gh_viewer_review_sheet(id, payload.as_ptr()) };
    }
}

unsafe extern "C" {
    fn gh_viewer_cards(id: u64, generation: u64, json: *const c_char);
    fn gh_viewer_card(
        viewer: u64,
        id: *const c_char,
        file_level: bool,
        width: f64,
        height: *mut f64,
    ) -> *mut c_void;
    fn gh_viewer_draw_card(
        viewer: u64,
        id: *const c_char,
        width: f64,
        height: f64,
        columns: isize,
        rows: isize,
        data: *mut c_void,
    ) -> bool;
    fn gh_viewer_drop_card(viewer: u64, id: *const c_char);
}

pub fn cards(id: u64, generation: u64, payload: &str) {
    if let Ok(payload) = CString::new(payload) {
        unsafe { gh_viewer_cards(id, generation, payload.as_ptr()) };
    }
}

/// The view of a comment card, and its height for a width.
pub fn card(
    viewer: u64,
    id: &str,
    file_level: bool,
    width: f64,
) -> Option<(std::ptr::NonNull<c_void>, f64)> {
    let id = CString::new(id).ok()?;
    let mut height = 0.;
    let view = unsafe { gh_viewer_card(viewer, id.as_ptr(), file_level, width, &raw mut height) };
    Some((std::ptr::NonNull::new(view)?, height))
}

/// Draws a card into BGRA pixels with premultiplied alpha.
pub fn draw_card(
    viewer: u64,
    id: &str,
    [width, height]: [f64; 2],
    [columns, rows]: [u32; 2],
) -> Option<Vec<u8>> {
    let id = CString::new(id).ok()?;
    let mut data = vec![0; columns as usize * rows as usize * 4];
    let pixels = data.as_mut_ptr().cast();
    let (columns, rows) = (columns as isize, rows as isize);
    unsafe { gh_viewer_draw_card(viewer, id.as_ptr(), width, height, columns, rows, pixels) }
        .then_some(data)
}

pub fn drop_card(viewer: u64, id: &str) {
    if let Ok(id) = CString::new(id) {
        unsafe { gh_viewer_drop_card(viewer, id.as_ptr()) };
    }
}

pub fn focus(window: &impl HasWindowHandle, id: u64, section: i32, backwards: bool) -> bool {
    unsafe { gh_viewer_focus(view(window), id, section, backwards) }
}

/// Whether the person asked for the web page of the Conversation with
/// `defaults write com.ipavlidakis.GHOrchestrator ConversationPage web`.
pub fn web_conversation() -> bool {
    // SAFETY: Reads one user default. The callers are on the main thread.
    unsafe { gh_viewer_web_conversation() }
}

pub fn focus_native(window: &impl HasWindowHandle) {
    unsafe { gh_viewer_focus_native(view(window)) };
}

pub fn ask_delete(id: u64, comment: &str) {
    unsafe extern "C" {
        fn gh_viewer_ask_delete(id: u64, comment: *const c_char);
    }
    if let Ok(comment) = CString::new(comment) {
        unsafe { gh_viewer_ask_delete(id, comment.as_ptr()) };
    }
}

pub fn look_up(window: &impl HasWindowHandle, text: &str, [x, y]: [f32; 2]) {
    if let Ok(text) = CString::new(text) {
        unsafe { gh_viewer_look_up(view(window), text.as_ptr(), x.into(), y.into()) };
    }
}

pub fn share(window: &impl HasWindowHandle, text: &str, [x, y]: [f32; 2]) {
    if let Ok(text) = CString::new(text) {
        unsafe { gh_viewer_share(view(window), text.as_ptr(), x.into(), y.into()) };
    }
}

pub fn speak(text: &str) {
    if let Ok(text) = CString::new(text) {
        unsafe { gh_viewer_speak(text.as_ptr()) };
    }
}

pub fn stop_speaking() {
    unsafe { gh_viewer_stop_speaking() };
}

pub fn speaking() -> bool {
    unsafe { gh_viewer_speaking() }
}

unsafe extern "C" {
    fn gh_viewer_look_up(view: *mut c_void, text: *const c_char, x: f64, y: f64);
    fn gh_viewer_share(view: *mut c_void, text: *const c_char, x: f64, y: f64);
    fn gh_viewer_speak(text: *const c_char);
    fn gh_viewer_stop_speaking();
    fn gh_viewer_speaking() -> bool;
}

pub fn layout_file_footer(id: u64, [x, y, width, height]: [f64; 4], value: &str) {
    if let Ok(payload) = CString::new(value) {
        unsafe { gh_viewer_layout_footer(id, x, y, width, height, payload.as_ptr()) };
    }
}

pub fn hide_file_footer(id: u64) {
    unsafe { gh_viewer_hide_footer(id) };
}

pub fn focus_footer(id: u64, backwards: bool) {
    unsafe { gh_viewer_focus_footer(id, backwards) };
}

pub fn digest(path: &str) -> Option<String> {
    let path = CString::new(path).ok()?;
    let mut out = [0; 32];
    unsafe { gh_viewer_digest(path.as_ptr(), out.as_mut_ptr()) };
    Some(out.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn load_avatar(id: u64, address: &str) {
    unsafe extern "C" {
        fn gh_viewer_load_avatar(id: u64, address: *const c_char);
    }
    if let Ok(address) = CString::new(address) {
        unsafe { gh_viewer_load_avatar(id, address.as_ptr()) };
    }
}

/// The status and bytes of one anonymous request, without a redirect. `None`
/// means no answer, or more than `limit` bytes. It blocks, so keep it off the
/// main thread.
pub fn fetch_picture(address: &str, limit: usize) -> Option<(u16, Vec<u8>)> {
    unsafe extern "C" {
        fn gh_viewer_fetch_picture(
            address: *const c_char,
            limit: usize,
            context: *mut c_void,
            deliver: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        ) -> u16;
    }
    unsafe extern "C" fn deliver(context: *mut c_void, bytes: *const u8, count: usize) {
        // SAFETY: `context` is the vector below, and Swift lends `count` bytes.
        unsafe {
            (*context.cast::<Vec<u8>>())
                .extend_from_slice(std::slice::from_raw_parts(bytes, count));
        }
    }
    let address = CString::new(address).ok()?;
    let mut bytes = Vec::new();
    let context = (&raw mut bytes).cast();
    // SAFETY: Swift calls `deliver` before it returns, if at all.
    let status = unsafe { gh_viewer_fetch_picture(address.as_ptr(), limit, context, deliver) };
    (status != 0).then_some((status, bytes))
}

pub fn relative_time(seconds: f64) -> String {
    let mut out = [0; 128];
    unsafe { gh_viewer_relative_time(seconds, out.as_mut_ptr(), out.len()) };
    CStr::from_bytes_until_nul(&out).map_or_else(
        |_| String::new(),
        |text| text.to_string_lossy().into_owned(),
    )
}

pub fn thread_title(line: &str) -> String {
    let Ok(input) = CString::new(line) else {
        return line.to_owned();
    };
    let mut buffer = [0; 1024];
    unsafe { gh_viewer_thread_title(input.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
    CStr::from_bytes_until_nul(&buffer)
        .ok()
        .filter(|text| !text.is_empty())
        .map_or_else(
            || line.to_owned(),
            |text| text.to_string_lossy().into_owned(),
        )
}

#[cfg(feature = "fixture")]
pub fn fixture_click(window: &impl HasWindowHandle, x: f64, y: f64) {
    unsafe extern "C" {
        fn gh_viewer_fixture_click(view: *mut c_void, x: f64, y: f64);
    }
    unsafe { gh_viewer_fixture_click(view(window), x, y) };
}

#[cfg(feature = "fixture")]
pub fn fixture_drag(window: &impl HasWindowHandle, [x1, y1, x2, y2]: [f64; 4], clicks: u32) {
    unsafe extern "C" {
        fn gh_viewer_fixture_drag(view: *mut c_void, x1: f64, y1: f64, x2: f64, y2: f64, n: u32);
    }
    unsafe { gh_viewer_fixture_drag(view(window), x1, y1, x2, y2, clicks) };
}

#[cfg(feature = "fixture")]
pub fn fixture_copy(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_copy(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_copy(view(window)) };
}

#[cfg(feature = "fixture")]
pub fn fixture_accessibility(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_accessibility(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_accessibility(view(window)) };
}

#[cfg(feature = "fixture")]
pub fn fixture_press_link(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_press_link(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_press_link(view(window)) };
}

#[cfg(feature = "fixture")]
pub fn fixture_review(id: u64, command: &str) {
    unsafe extern "C" {
        fn gh_viewer_fixture_review(id: u64, command: *const c_char);
    }
    if let Ok(command) = CString::new(command) {
        unsafe { gh_viewer_fixture_review(id, command.as_ptr()) };
    }
}

#[cfg(feature = "fixture")]
pub fn fixture_arm_footer_menu(id: u64) {
    unsafe extern "C" {
        fn gh_viewer_fixture_arm_footer_menu(id: u64);
    }
    unsafe { gh_viewer_fixture_arm_footer_menu(id) };
}

#[cfg(feature = "fixture")]
pub fn fixture_footer(id: u64, query: bool, value: Option<&str>) {
    unsafe extern "C" {
        fn gh_viewer_fixture_footer(id: u64, query: bool, value: *const c_char);
    }
    let value = value.and_then(|value| CString::new(value).ok());
    unsafe {
        gh_viewer_fixture_footer(
            id,
            query,
            value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
        )
    };
}

#[cfg(feature = "fixture")]
pub fn fixture_report(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_report(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_report(view(window)) };
}

#[cfg(feature = "fixture")]
pub fn fixture_close(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_close(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_close(view(window)) };
}

#[cfg(feature = "fixture")]
pub fn fixture_space(window: &impl HasWindowHandle) {
    unsafe extern "C" {
        fn gh_viewer_fixture_space(view: *mut c_void);
    }
    unsafe { gh_viewer_fixture_space(view(window)) };
}
