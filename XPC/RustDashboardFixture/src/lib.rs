use std::panic::catch_unwind;

const OK: u32 = 0;
const REJECTED: u32 = 1;
const PANICKED: u32 = 2;

#[repr(C)]
struct Text {
    bytes: *const u8,
    count: usize,
}

impl From<&'static str> for Text {
    fn from(value: &'static str) -> Self {
        Self {
            bytes: value.as_ptr(),
            count: value.len(),
        }
    }
}

#[repr(C)]
pub struct Row {
    number: u32,
    draft: u8,
    title: Text,
    head: Text,
}

fn fixture_row(category: u32) -> Option<Row> {
    match category {
        0 => Some(Row {
            number: 1,
            draft: 1,
            title: "Rust fixture — café".into(),
            head: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
        }),
        2 => panic!("intentional dashboard fixture panic"),
        _ => None,
    }
}

/// # Safety
/// A non-null `row` must point to properly aligned, writable storage for one Row.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_rust_dashboard_fixture_read(category: u32, row: *mut Row) -> u32 {
    if row.is_null() {
        return REJECTED;
    }

    match catch_unwind(|| fixture_row(category)) {
        Ok(Some(value)) => {
            // SAFETY: The caller provides exclusive output storage for this call.
            unsafe { row.write(value) };
            OK
        }
        Ok(None) => REJECTED,
        Err(_) => PANICKED,
    }
}
