//! One app for each session: a named mutex, and a message to the hidden window of
//! the first instance. The window also owns the tray icon.

use crate::tray;
use std::{cell::OnceCell, thread, time::Duration};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, FindWindowW,
    GetWindowThreadProcessId, PostMessageW, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
    WNDCLASSW,
};
use windows::core::{PCWSTR, w};

const MUTEX: PCWSTR = w!("Local\\com.ipavlidakis.GHOrchestrator");
const CLASS: PCWSTR = w!("com.ipavlidakis.GHOrchestrator");
const SHOW: u32 = WM_APP + 2;

thread_local! {
    static ON_SHOW: OnceCell<Box<dyn Fn()>> = const { OnceCell::new() };
    static WINDOW: OnceCell<HWND> = const { OnceCell::new() };
}

/// Returns `false` after it told the running app to show its dashboard: this process
/// must end. Call it on the thread that then runs the message loop, which calls
/// `on_show` when a later launch asks for that.
pub fn claim_instance(on_show: impl Fn() + 'static) -> bool {
    // SAFETY: the name is a static string. The handle stays open until the process ends.
    let taken = unsafe {
        CreateMutexW(None, false, MUTEX).is_ok() && GetLastError() == ERROR_ALREADY_EXISTS
    };
    if taken {
        show_first_instance();
        return false;
    }
    ON_SHOW.with(|slot| {
        let _ = slot.set(Box::new(on_show));
    });
    if let Err(error) = create_window() {
        eprintln!("no window for a second launch: {error}");
    }
    true
}

fn show_first_instance() {
    // The first instance can still be on its way to its window.
    for _ in 0..50 {
        // SAFETY: the class name is static, and the out pointer is a local.
        unsafe {
            if let Ok(window) = FindWindowW(CLASS, None) {
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                // Windows lets only the process in front give the focus away.
                let _ = AllowSetForegroundWindow(process);
                let _ = PostMessageW(Some(window), SHOW, WPARAM(0), LPARAM(0));
                return;
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The hidden window of this thread, after it claimed the instance.
pub(crate) fn window() -> Option<HWND> {
    WINDOW.with(|window| window.get().copied())
}

/// A top-level window that is never shown. A message-only window would miss the
/// broadcasts that the tray icon needs.
fn create_window() -> windows::core::Result<()> {
    // SAFETY: the class and its procedure live as long as the process, and every
    // pointer in the calls is a static string or null.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        WINDOW.with(|slot| {
            let _ = slot.set(window);
        });
    }
    Ok(())
}

/// SAFETY: Windows calls this for our window, on the thread that created it.
unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == SHOW {
        ON_SHOW.with(|slot| {
            if let Some(on_show) = slot.get() {
                on_show();
            }
        });
        return LRESULT(0);
    }
    if tray::handle(message, wparam, lparam) {
        return LRESULT(0);
    }
    // SAFETY: the arguments are the ones that Windows passed in.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}
