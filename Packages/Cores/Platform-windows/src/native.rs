//! The Win32 calls. Each string is NUL-terminated UTF-16 that lives through its call.

use std::{cmp::Ordering, io, ptr};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Globalization::{CompareStringEx, LINGUISTIC_IGNORECASE, SORT_DIGITSASNUMBERS};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD,
    RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{PCWSTR, w};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Opens a URL that the caller has checked, with the default handler.
pub fn open(url: &str) {
    let url = wide(url);
    // SAFETY: both strings are NUL-terminated and the other arguments are null.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// The app has no console, so this is the only sign of a failed start.
pub fn show_start_failure() {
    // SAFETY: both strings are NUL-terminated constants and there is no owner.
    unsafe {
        MessageBoxW(
            None,
            w!("GHOrchestrator could not start."),
            w!("GHOrchestrator"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn compare_names(left: &str, right: &str) -> Ordering {
    let utf16 = |text: &str| text.encode_utf16().collect::<Vec<_>>();
    // SAFETY: the slices carry their lengths. A null locale name is the user's locale.
    let result = unsafe {
        CompareStringEx(
            PCWSTR::null(),
            LINGUISTIC_IGNORECASE | SORT_DIGITSASNUMBERS,
            &utf16(left),
            &utf16(right),
            None,
            None,
            None,
        )
    };
    // 1, 2 and 3 are less, equal and greater. 0 is a failure.
    match result.0 {
        1 => Ordering::Less,
        3 => Ordering::Greater,
        _ => left.cmp(right),
    }
}

fn status(error: WIN32_ERROR) -> io::Result<()> {
    if error == ERROR_SUCCESS {
        return Ok(());
    }
    Err(io::Error::from_raw_os_error(error.0 as i32))
}

/// Reads a current-user value of one type into `buffer`. `None` when it does not exist.
fn get(
    key: &str,
    name: &str,
    kind: REG_ROUTINE_FLAGS,
    buffer: &mut [u8],
) -> io::Result<Option<usize>> {
    let (key, name) = (wide(key), wide(name));
    let mut size = buffer.len() as u32;
    // SAFETY: `size` is the length of `buffer`, so the call cannot write past it.
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(ptr::from_mut(&mut size)),
        )
    };
    if error == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    status(error).map(|()| Some(size as usize))
}

pub fn string(key: &str, name: &str) -> io::Result<Option<String>> {
    let mut buffer = [0; 2048];
    let size = get(key, name, RRF_RT_REG_SZ, &mut buffer)?;
    Ok(size.map(|size| {
        let units = buffer[..size]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|unit| *unit != 0)
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&units)
    }))
}

pub fn first_byte(key: &str, name: &str) -> io::Result<Option<u8>> {
    let mut buffer = [0; 64];
    let size = get(key, name, RRF_RT_REG_BINARY, &mut buffer)?;
    Ok(size.filter(|size| *size > 0).map(|_| buffer[0]))
}

pub fn apps_use_dark_theme() -> bool {
    let mut value = [0; 4];
    let key = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    let read = get(key, "AppsUseLightTheme", RRF_RT_REG_DWORD, &mut value);
    matches!(read, Ok(Some(4))) && value == [0; 4]
}

/// Writes a current-user value and creates its key.
fn set(key: &str, name: &str, kind: u32, data: &[u8]) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: the pointer and the length describe `data`.
    status(unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    })
}

pub fn set_string(key: &str, name: &str, value: &str) -> io::Result<()> {
    let bytes: Vec<u8> = wide(value).into_iter().flat_map(u16::to_le_bytes).collect();
    set(key, name, REG_SZ.0, &bytes)
}

#[cfg(test)]
pub fn set_binary(key: &str, name: &str, value: &[u8]) -> io::Result<()> {
    set(
        key,
        name,
        windows::Win32::System::Registry::REG_BINARY.0,
        value,
    )
}

/// Succeeds when the value does not exist.
pub fn delete_value(key: &str, name: &str) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both strings are NUL-terminated.
    let error = unsafe {
        RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
        )
    };
    if error == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    status(error)
}

#[cfg(test)]
pub fn delete_tree(key: &str) -> io::Result<()> {
    use windows::Win32::System::Registry::RegDeleteTreeW;
    let key = wide(key);
    // SAFETY: the string is NUL-terminated.
    status(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) })
}
