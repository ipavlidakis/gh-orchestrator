//! The Win32 calls of the tray proof. All of the crate's unsafe code is here.
//! Call every function on GPUI's main thread: its message loop serves our window.

use std::{cell::OnceCell, sync::mpsc::Sender};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
        },
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect},
        System::{
            LibraryLoader::GetModuleHandleW,
            Threading::{CreateMutexW, GetCurrentProcessId},
        },
        UI::{
            HiDpi::{
                AreDpiAwarenessContextsEqual, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                GetDpiForWindow, GetThreadDpiAwarenessContext,
            },
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER,
                Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, CalculatePopupWindowPosition, CreateWindowExW,
                DefWindowProcW, FindWindowExW, FindWindowW, GetForegroundWindow, GetWindowRect,
                GetWindowThreadProcessId, IDI_APPLICATION, LoadIconW, PostMessageW, RegisterClassW,
                RegisterWindowMessageW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, TPM_BOTTOMALIGN,
                TPM_CENTERALIGN, TPM_VERTICAL, TPM_WORKAREA, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
                WM_CONTEXTMENU, WM_USER, WNDCLASSW,
            },
        },
    },
    core::{PCWSTR, w},
};

const CLASS: PCWSTR = w!("GHOTrayProof");
const TRAY_MESSAGE: u32 = WM_APP + 1;
const SHOW_MESSAGE: u32 = WM_APP + 2;
const ICON_ID: u32 = 1;
/// `NIN_SELECT` and `NIN_KEYSELECT`, which the `windows` crate does not have.
const SELECT: u32 = WM_USER;
const KEY_SELECT: u32 = WM_USER + 1;

pub enum Event {
    /// A click on the tray icon, at its anchor point.
    Click(i32, i32),
    /// A second launch.
    Show,
}

struct Tray {
    events: Sender<Event>,
    taskbar_created: u32,
}

thread_local! {
    static TRAY: OnceCell<Tray> = const { OnceCell::new() };
}

/// Returns `false` after it told the running instance to show its window.
pub fn claim_instance() -> bool {
    // SAFETY: the name is a static string. The handle stays open until the process exits.
    let first = unsafe {
        CreateMutexW(None, false, w!("Local\\GHOrchestratorTrayProof")).is_ok()
            && GetLastError() != ERROR_ALREADY_EXISTS
    };
    if !first {
        // SAFETY: the class name is static, and the out pointer is a local.
        unsafe {
            if let Ok(window) = FindWindowW(CLASS, None) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                // Windows lets only the process in front give the focus away.
                let _ = AllowSetForegroundWindow(process);
                let _ = PostMessageW(Some(window), SHOW_MESSAGE, WPARAM(0), LPARAM(0));
            }
        }
    }
    first
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// Adds the icon, with the version 4 callback messages.
fn add_icon(window: HWND) {
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    for (to, from) in data
        .szTip
        .iter_mut()
        .zip("GHOrchestrator tray proof".encode_utf16())
    {
        *to = from;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: `data` is initialized, its size is set, and the calls do not keep the pointer.
    let added = unsafe {
        data.hIcon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        Shell_NotifyIconW(NIM_ADD, &data).as_bool()
            && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool()
    };
    println!(
        "{}",
        if added {
            "registered"
        } else {
            "registration failed"
        }
    );
}

/// SAFETY: Windows calls this for our window, on the thread that created it.
unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let handled = TRAY.with(|tray| {
        let Some(tray) = tray.get() else {
            return false;
        };
        if message == tray.taskbar_created {
            // Explorer restarted and forgot every icon.
            add_icon(window);
        } else if message == TRAY_MESSAGE {
            let event = lparam.0 as u32 & 0xFFFF;
            if [SELECT, KEY_SELECT, WM_CONTEXTMENU].contains(&event) {
                // The anchor is two signed words: monitors left of the first are negative.
                let x = i32::from(wparam.0 as u16 as i16);
                let y = i32::from((wparam.0 >> 16) as u16 as i16);
                let _ = tray.events.send(Event::Click(x, y));
            }
        } else if message == SHOW_MESSAGE {
            let _ = tray.events.send(Event::Show);
        } else {
            return false;
        }
        true
    });
    if handled {
        LRESULT(0)
    } else {
        // SAFETY: the arguments are the ones that Windows passed in.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}

/// Creates the hidden window that owns the icon, and adds the icon.
pub fn install(events: Sender<Event>) -> windows::core::Result<HWND> {
    // SAFETY: the class and the strings are static, and the procedure matches its type.
    // The window is top-level, not message-only, so that it gets `TaskbarCreated`.
    let window = unsafe {
        let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
        TRAY.with(|tray| {
            tray.get_or_init(|| Tray {
                events,
                taskbar_created,
            });
        });
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            lpszClassName: CLASS,
            ..Default::default()
        });
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            CLASS,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    add_icon(window);
    Ok(window)
}

pub fn remove_icon(window: HWND) {
    // SAFETY: `data` is initialized and the call does not keep the pointer.
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(window)) };
}

pub fn per_monitor_v2() -> bool {
    // SAFETY: both calls only read the thread's DPI context.
    unsafe {
        AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        )
        .as_bool()
    }
}

/// The visible window of this process with this title.
pub fn find_window(title: &str) -> Option<HWND> {
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut previous = None;
    loop {
        // SAFETY: `title` ends in zero and lives across the calls.
        unsafe {
            let window =
                FindWindowExW(None, previous, PCWSTR::null(), PCWSTR(title.as_ptr())).ok()?;
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == GetCurrentProcessId() {
                return Some(window);
            }
            previous = Some(window);
        }
    }
}

/// GPUI keeps the bounds of a hidden window until it shows the window itself, and this
/// proof shows it with `ShowWindow`. So give the window its size here, in logical pixels.
pub fn resize(window: HWND, width: i32, height: i32) {
    // SAFETY: a stale handle makes these calls fail, nothing more.
    unsafe {
        let dpi = GetDpiForWindow(window) as i32;
        let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(
            window,
            None,
            0,
            0,
            width * dpi / 96,
            height * dpi / 96,
            flags,
        );
    }
}

/// Puts the window next to the tray icon, inside the work area, for a taskbar on any edge.
pub fn place(window: HWND, tray: HWND, anchor: (i32, i32)) {
    // SAFETY: every pointer is to a local that lives across its call.
    unsafe {
        let identifier = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: tray,
            uID: ICON_ID,
            ..Default::default()
        };
        let (icon, found) = match Shell_NotifyIconGetRect(&identifier) {
            Ok(rect) => (rect, true),
            // Without a rectangle, keep clear of the click point only.
            Err(_) => (
                RECT {
                    left: anchor.0,
                    top: anchor.1,
                    right: anchor.0 + 1,
                    bottom: anchor.1 + 1,
                },
                false,
            ),
        };
        println!("icon rectangle found={found} {icon:?}");
        let mut current = RECT::default();
        if GetWindowRect(window, &mut current).is_err() {
            return;
        }
        let size = SIZE {
            cx: current.right - current.left,
            cy: current.bottom - current.top,
        };
        let anchor = POINT {
            x: anchor.0,
            y: anchor.1,
        };
        let flags = TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_VERTICAL | TPM_WORKAREA;
        let mut target = RECT::default();
        if let Err(error) =
            CalculatePopupWindowPosition(&anchor, &size, flags.0, Some(&icon), &mut target)
        {
            println!("no popup position: {error}");
            return;
        }
        let _ = SetWindowPos(
            window,
            None,
            target.left,
            target.top,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER,
        );
    }
}

/// Prints where the window is and whether the work area of its monitor holds it.
pub fn report_position(window: HWND) {
    // SAFETY: every pointer is to a local that lives across its call.
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_err() {
            return;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let work = info.rcWork;
        let inside = rect.left >= work.left
            && rect.top >= work.top
            && rect.right <= work.right
            && rect.bottom <= work.bottom;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        println!("position {rect:?} size={width}x{height} work {work:?} inside={inside}");
    }
}

pub fn show(window: HWND) {
    // SAFETY: a stale handle makes these calls fail, nothing more.
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let accepted = SetForegroundWindow(window).as_bool();
        println!(
            "foreground accepted={accepted} front={}",
            GetForegroundWindow() == window
        );
    }
}

pub fn hide(window: HWND) {
    // SAFETY: as in `show`.
    let _ = unsafe { ShowWindow(window, SW_HIDE) };
}
