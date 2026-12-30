//! The icon of the app in the notification area, and the dashboard window that it
//! shows next to it. Both live on the thread that claimed the instance, whose
//! hidden window gets the messages.

use gh_platform::TrayCommand;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, OnceCell},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CalculatePopupWindowPosition, CreateIcon, CreatePopupMenu, DestroyMenu, HICON,
    IsIconic, KillTimer, MF_STRING, PostMessageW, RegisterWindowMessageW, SW_HIDE, SW_RESTORE,
    SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetTimer, SetWindowPos,
    ShowWindow, TPM_BOTTOMALIGN, TPM_CENTERALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TPM_VERTICAL, TPM_WORKAREA, TrackPopupMenuEx, WM_APP, WM_CONTEXTMENU, WM_LBUTTONDOWN, WM_NULL,
    WM_TIMER, WM_USER,
};
use windows::core::{HSTRING, w};

/// The callback message of the icon.
const CALLBACK: u32 = WM_APP + 1;
/// `wparam` is the dashboard window, `lparam` its width and height in logical pixels.
const SHOW_DASHBOARD: u32 = WM_APP + 3;
/// `wparam` is the dashboard window.
const HIDE_DASHBOARD: u32 = WM_APP + 4;
const ICON_ID: u32 = 1;
const RETRY_TIMER: usize = 1;
const RETRY_MILLISECONDS: u32 = 2000;
/// After these, something is wrong for longer than a login takes.
const QUICK_RETRIES: u32 = 15;
const SLOW_RETRY_MILLISECONDS: u32 = 30_000;
/// `NIN_SELECT` and `NIN_KEYSELECT`, which the `windows` crate does not have.
const SELECT: u32 = WM_USER;
const KEY_SELECT: u32 = WM_USER + 1;
/// Windows sends two key selections for one press of Enter.
const KEY_REPEAT: Duration = Duration::from_millis(200);
const PIXELS: i32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Whether the notification area now shows the icon.
    Present(bool),
    /// The left button went down on the icon. The click follows when it goes up.
    Press,
    Click,
    /// A choice in the menu of the icon.
    Menu(TrayCommand),
}

struct Tray {
    window: HWND,
    report: Box<dyn Fn(TrayEvent)>,
    taskbar_created: u32,
    added: Cell<bool>,
    failures: Cell<u32>,
    /// Made once: Windows keeps what it gets until the handle is destroyed.
    icon: HICON,
    /// Where the last click on the icon was.
    anchor: Cell<Option<POINT>>,
    key_selected: Cell<Option<Instant>>,
}

thread_local! {
    static TRAY: OnceCell<Tray> = const { OnceCell::new() };
    /// The only window that the messages may show or hide.
    static DASHBOARD: Cell<usize> = const { Cell::new(0) };
}

/// Adds the icon. Returns whether it is there now. Where Windows is not ready for
/// it, as early in a login, it tries again and reports when it is there.
///
/// Call it once, on the thread that claimed the instance, before the message loop.
pub fn show_icon(report: impl Fn(TrayEvent) + 'static) -> bool {
    let Some(window) = crate::instance::window() else {
        return false;
    };
    // SAFETY: the name is a static string.
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    TRAY.with(|tray| {
        let tray = tray.get_or_init(|| Tray {
            window,
            report: Box::new(report),
            taskbar_created,
            added: Cell::new(false),
            failures: Cell::new(0),
            icon: icon(),
            anchor: Cell::new(None),
            key_selected: Cell::new(None),
        });
        add(tray);
        tray.added.get()
    })
}

/// Call it on the same thread, after the message loop ended.
pub fn remove_icon() {
    TRAY.with(|tray| {
        if let Some(tray) = tray.get() {
            // SAFETY: the data is initialized and the call does not keep the pointer.
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(tray.window)) };
        }
    });
}

/// Shows the dashboard next to the icon and gives it the keyboard. This only posts
/// a message, so it is safe while the app updates the window.
pub fn show_dashboard(window: &impl HasWindowHandle, width: u16, height: u16) {
    let size = LPARAM(((u32::from(height) << 16) | u32::from(width)) as isize);
    post(window, SHOW_DASHBOARD, size);
}

/// Hides the dashboard. This only posts a message, as `show_dashboard` does.
pub fn hide_dashboard(window: &impl HasWindowHandle) {
    post(window, HIDE_DASHBOARD, LPARAM(0));
}

fn post(window: &impl HasWindowHandle, message: u32, lparam: LPARAM) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let (RawWindowHandle::Win32(handle), Some(own)) = (handle.as_raw(), crate::instance::window())
    else {
        return;
    };
    let dashboard = WPARAM(handle.hwnd.get() as usize);
    DASHBOARD.set(dashboard.0);
    // SAFETY: the window is ours, and the message carries numbers only.
    if let Err(error) = unsafe { PostMessageW(Some(own), message, dashboard, lparam) } {
        eprintln!("the dashboard did not change: {error}");
    }
}

/// Handles the messages of the icon and of the dashboard. Returns `false` for others.
pub(crate) fn handle(message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    TRAY.with(|tray| {
        let tray = tray.get();
        match message {
            CALLBACK => {
                if let Some(tray) = tray {
                    clicked(tray, wparam, lparam);
                }
            }
            SHOW_DASHBOARD => {
                if let Some(window) = own_window(wparam) {
                    let size = lparam.0 as u32;
                    show(tray, window, (size & 0xFFFF) as i32, (size >> 16) as i32);
                }
            }
            HIDE_DASHBOARD => {
                if let Some(window) = own_window(wparam) {
                    // SAFETY: a stale handle makes this fail, nothing more.
                    let _ = unsafe { ShowWindow(window, SW_HIDE) };
                }
            }
            WM_TIMER if wparam.0 == RETRY_TIMER => {
                if let Some(tray) = tray {
                    add(tray);
                }
            }
            _ => match tray {
                // Explorer restarted and forgot every icon.
                Some(tray) if message == tray.taskbar_created => {
                    tray.added.set(false);
                    tray.failures.set(0);
                    add(tray);
                }
                _ => return false,
            },
        }
        true
    })
}

fn clicked(tray: &Tray, wparam: WPARAM, lparam: LPARAM) {
    let event = lparam.0 as u32 & 0xFFFF;
    if event == WM_LBUTTONDOWN {
        (tray.report)(TrayEvent::Press);
        return;
    }
    // A right click, Shift+F10 and the menu key send `WM_CONTEXTMENU`.
    if ![SELECT, KEY_SELECT, WM_CONTEXTMENU].contains(&event) {
        return;
    }
    if event == KEY_SELECT {
        let now = Instant::now();
        let last = tray.key_selected.replace(Some(now));
        if last.is_some_and(|last| now.duration_since(last) < KEY_REPEAT) {
            return;
        }
    }
    // Two signed words: a monitor left of the first one has negative positions.
    let anchor = POINT {
        x: i32::from(wparam.0 as u16 as i16),
        y: i32::from((wparam.0 >> 16) as u16 as i16),
    };
    let report = if event == WM_CONTEXTMENU {
        let Some(command) = menu(tray.window, anchor) else {
            return;
        };
        TrayEvent::Menu(command)
    } else {
        TrayEvent::Click
    };
    // Where the dashboard goes, if this opens it.
    tray.anchor.set(Some(anchor));
    (tray.report)(report);
}

/// Shows the menu at the point and returns the choice. It runs its own message
/// loop until the menu closes.
fn menu(window: HWND, at: POINT) -> Option<TrayCommand> {
    // SAFETY: the menu is ours until we destroy it, the labels live across their
    // calls, and the window belongs to this thread.
    let chosen = unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (id, command) in (1..).zip(TrayCommand::MENU) {
            let _ = AppendMenuW(menu, MF_STRING, id, &HSTRING::from(command.label()));
        }
        // Without this and the message after, a click outside leaves the menu open.
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN;
        let chosen = TrackPopupMenuEx(menu, flags.0, at.x, at.y, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen
    };
    // With `TPM_RETURNCMD` the result is the id, or 0 for none.
    let index = usize::try_from(chosen.0).ok()?.checked_sub(1)?;
    TrayCommand::MENU.get(index).copied()
}

/// Any process can post to our hidden window, so take only the dashboard.
fn own_window(wparam: WPARAM) -> Option<HWND> {
    (wparam.0 != 0 && wparam.0 == DASHBOARD.get()).then_some(HWND(wparam.0 as *mut _))
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: ICON_ID,
        ..Default::default()
    }
}

/// The app icon, from the pixels that the Linux tray uses: ARGB, which Windows
/// reads as BGRA.
fn icon() -> HICON {
    let mut pixels = include_bytes!("../../Platform-linux/icons/icon-32.argb").to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.reverse();
    }
    // The alpha channel decides what shows, so the mask stays empty.
    let mask = [0u8; (PIXELS * PIXELS / 8) as usize];
    // SAFETY: both buffers have the size that the other arguments say.
    unsafe { CreateIcon(None, PIXELS, PIXELS, 1, 32, mask.as_ptr(), pixels.as_ptr()) }
        .unwrap_or_default()
}

/// Adds the icon, or sets a timer to try again.
fn add(tray: &Tray) {
    let mut data = data(tray.window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = CALLBACK;
    data.hIcon = tray.icon;
    for (to, from) in data.szTip.iter_mut().zip("GHOrchestrator".encode_utf16()) {
        *to = from;
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    // SAFETY: the data is initialized, its size is set, and the calls do not keep
    // the pointer. The timer belongs to our window.
    let added = unsafe {
        // `TaskbarCreated` also comes when the scale of the primary display changes,
        // with the icon still there. Windows refuses to add it a second time.
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        let added = Shell_NotifyIconW(NIM_ADD, &data).as_bool()
            && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool();
        if added {
            tray.failures.set(0);
            let _ = KillTimer(Some(tray.window), RETRY_TIMER);
        } else {
            // An icon without version 4 would send other messages.
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let failures = tray.failures.get().saturating_add(1);
            tray.failures.set(failures);
            let wait = if failures > QUICK_RETRIES {
                SLOW_RETRY_MILLISECONDS
            } else {
                RETRY_MILLISECONDS
            };
            SetTimer(Some(tray.window), RETRY_TIMER, wait, None);
        }
        added
    };
    if added {
        // The runner check counts these lines.
        eprintln!("added the tray icon");
    }
    if tray.added.replace(added) != added {
        (tray.report)(TrayEvent::Present(added));
    }
}

fn show(tray: Option<&Tray>, window: HWND, width: i32, height: i32) {
    if let Some(tray) = tray.filter(|tray| tray.added.get()) {
        place(tray, window, width, height);
    }
    // SAFETY: a stale handle makes these calls fail, nothing more.
    unsafe {
        let how = if IsIconic(window).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(window, how);
        let _ = SetForegroundWindow(window);
    }
}

fn work_area(point: POINT) -> Option<(RECT, i32)> {
    // SAFETY: every pointer is to a local that lives across its call.
    unsafe {
        let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let (mut dpi, mut unused) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
        Some((info.rcWork, dpi as i32))
    }
}

/// The corner of the primary work area, where the notification area usually is.
fn corner() -> POINT {
    // The primary monitor starts at the origin.
    work_area(POINT::default()).map_or_else(POINT::default, |(work, _)| POINT {
        x: work.right,
        y: work.bottom,
    })
}

/// Puts the window next to the icon, inside the work area, for a taskbar on any
/// edge, with its size for the scale of that monitor.
fn place(tray: &Tray, window: HWND, width: i32, height: i32) {
    let identifier = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: tray.window,
        uID: ICON_ID,
        ..Default::default()
    };
    // SAFETY: the identifier lives across the call.
    let found = unsafe { Shell_NotifyIconGetRect(&identifier) }.ok();
    let anchor = tray.anchor.take().unwrap_or_else(|| {
        found.map_or_else(corner, |icon| POINT {
            x: (icon.left + icon.right) / 2,
            y: (icon.top + icon.bottom) / 2,
        })
    });
    // Without a rectangle of the icon, keep clear of the anchor only.
    let icon = found.unwrap_or(RECT {
        left: anchor.x,
        top: anchor.y,
        right: anchor.x + 1,
        bottom: anchor.y + 1,
    });
    let Some((work, dpi)) = work_area(anchor) else {
        return;
    };
    let size = SIZE {
        cx: (width * dpi / 96).min(work.right - work.left),
        cy: (height * dpi / 96).min(work.bottom - work.top),
    };
    // SAFETY: every pointer is to a local that lives across its call, and a stale
    // handle makes the calls fail.
    unsafe {
        // Move to the monitor first: a change of scale makes the app resize the window.
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, None, work.left, work.top, 0, 0, flags);
        let align = TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_VERTICAL | TPM_WORKAREA;
        let mut target = RECT::default();
        if CalculatePopupWindowPosition(&anchor, &size, align.0, Some(&icon), &mut target).is_err()
        {
            return;
        }
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(
            window,
            None,
            target.left,
            target.top,
            size.cx,
            size.cy,
            flags,
        );
    }
}
