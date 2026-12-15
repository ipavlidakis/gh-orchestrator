use std::collections::HashSet;
use std::mem::MaybeUninit;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::str;

const MAX_MATCHES: usize = 1_000;
const MAX_PAGE_ROWS: usize = 100;
const MAX_PAGE_TEXT: usize = 1 << 20;
const MAX_KEY_TEXT: usize = 4_096;

#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Status {
    Done,
    Next,
    Panicked,
    Bounds,
    SearchCap,
    DeniedRow,
    NullRow,
    Repository,
    RequiredFields,
    Number,
    Cursor,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Text {
    offset: u32,
    length: u32,
}

impl Text {
    fn read(self, arena: &[u8]) -> Result<&str, Status> {
        let start = self.offset as usize;
        let end = start.checked_add(self.length as usize).ok_or(Status::Bounds)?;
        str::from_utf8(arena.get(start..end).ok_or(Status::Bounds)?).map_err(|_| Status::Bounds)
    }
}

#[derive(Default)]
#[repr(C)]
struct InputRow {
    number: i64,
    repository_key: Text,
    head: Text,
    commit_oid: Text,
    rollup_state: Text,
    review_decision: Text,
    mergeable: Text,
    is_null: u8,
    is_pull_request: u8,
    is_forbidden: u8,
    is_head_withheld: u8,
    are_checks_withheld: u8,
    has_required_fields: u8,
    rollup_is_absent: u8,
}

#[repr(C)]
pub struct Page {
    issue_count: i64,
    rows: *const InputRow,
    count: usize,
    text: *const u8,
    text_count: usize,
    cursor: Text,
    has_next_page: u8,
    has_out_of_bounds_denial: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Review {
    #[default]
    None,
    Required,
    Approved,
    ChangesRequested,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Mergeable {
    #[default]
    Unknown,
    Mergeable,
    Conflicting,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Check {
    None,
    #[default]
    Unavailable,
    Pending,
    Passing,
    Failing,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Selection {
    include: u8,
    retain_head: u8,
    review: Review,
    mergeable: Mergeable,
    checks: Check,
}

#[derive(Default)]
pub struct ListingState {
    rows: HashSet<(String, i64)>,
    cursors: HashSet<String>,
}

impl ListingState {
    fn project(
        &mut self,
        page: &Page,
        rows: &[InputRow],
        text: &[u8],
        output: &mut [MaybeUninit<Selection>],
    ) -> Result<Status, Status> {
        if page.issue_count > MAX_MATCHES as i64 {
            return Err(Status::SearchCap);
        }
        if page.has_out_of_bounds_denial != 0
            || rows.iter().any(|row| row.is_forbidden != 0 && row.is_null == 0)
        {
            return Err(Status::DeniedRow);
        }

        for (row, selected) in rows.iter().zip(output) {
            selected.write(self.select(row, text)?);
        }

        if page.has_next_page == 0 {
            return Ok(Status::Done);
        }
        let cursor = page.cursor.read(text)?;
        if cursor.is_empty() || cursor.len() > MAX_KEY_TEXT || !self.cursors.insert(cursor.into()) {
            return Err(Status::Cursor);
        }
        if self.cursors.len() >= MAX_MATCHES {
            return Err(Status::Bounds);
        }
        Ok(Status::Next)
    }

    fn select(&mut self, row: &InputRow, text: &[u8]) -> Result<Selection, Status> {
        if row.is_forbidden != 0 {
            return Ok(Selection::default());
        }
        if row.is_null != 0 {
            return Err(Status::NullRow);
        }
        if row.is_pull_request == 0 {
            return Ok(Selection::default());
        }
        let repository = row.repository_key.read(text)?;
        if repository.is_empty() || repository.len() > MAX_KEY_TEXT {
            return Err(Status::Repository);
        }
        if row.has_required_fields == 0 {
            return Err(Status::RequiredFields);
        }
        if row.number <= 0 {
            return Err(Status::Number);
        }

        let head = row.head.read(text)?;
        let commit = row.commit_oid.read(text)?;
        let has_head = row.is_head_withheld == 0
            && matches!(head.len(), 40 | 64)
            && head.bytes().all(|byte| byte.is_ascii_hexdigit());
        let checks = if has_head && row.are_checks_withheld == 0 && head.eq_ignore_ascii_case(commit) {
            if row.rollup_is_absent != 0 {
                Check::None
            } else {
                match row.rollup_state.read(text)? {
                    "SUCCESS" => Check::Passing,
                    "EXPECTED" | "PENDING" => Check::Pending,
                    "ERROR" | "FAILURE" => Check::Failing,
                    _ => Check::Unavailable,
                }
            }
        } else {
            Check::Unavailable
        };
        let review = match row.review_decision.read(text)? {
            "REVIEW_REQUIRED" => Review::Required,
            "APPROVED" => Review::Approved,
            "CHANGES_REQUESTED" => Review::ChangesRequested,
            _ => Review::None,
        };
        let mergeable = match row.mergeable.read(text)? {
            "MERGEABLE" => Mergeable::Mergeable,
            "CONFLICTING" => Mergeable::Conflicting,
            _ => Mergeable::Unknown,
        };
        let include = self.rows.insert((repository.into(), row.number));
        if self.rows.len() > MAX_MATCHES {
            return Err(Status::Bounds);
        }
        Ok(Selection {
            include: u8::from(include),
            retain_head: u8::from(has_head),
            review,
            mergeable,
            checks,
        })
    }
}

fn contain(project: impl FnOnce() -> Result<Status, Status>) -> Status {
    match catch_unwind(AssertUnwindSafe(project)) {
        Ok(Ok(status) | Err(status)) => status,
        Err(_) => Status::Panicked,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gh_rust_dashboard_listing_create() -> *mut ListingState {
    catch_unwind(|| Box::into_raw(Box::new(ListingState::default()))).unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// Non-null pointers must be aligned and valid for this call. The state and output must be
/// exclusive and disjoint from all inputs. Output has writable space for `page.count` slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_rust_dashboard_listing_page(
    state: *mut ListingState,
    page: *const Page,
    output: *mut Selection,
) -> Status {
    contain(|| {
        // SAFETY: The caller guarantees valid pointers. Null is rejected before use.
        let state = unsafe { state.as_mut() }.ok_or(Status::Bounds)?;
        let page = unsafe { page.as_ref() }.ok_or(Status::Bounds)?;
        if page.count > MAX_PAGE_ROWS || page.text_count > MAX_PAGE_TEXT {
            return Err(Status::Bounds);
        }
        let text = if page.text_count == 0 {
            &[]
        } else {
            if page.text.is_null() {
                return Err(Status::Bounds);
            }
            // SAFETY: The caller supplies the initialized text, and length is bounded above.
            unsafe { slice::from_raw_parts(page.text, page.text_count) }
        };
        if page.count == 0 {
            return state.project(page, &[], text, &mut []);
        }
        if page.rows.is_null() || output.is_null() {
            return Err(Status::Bounds);
        }
        // SAFETY: The caller provides disjoint storage for the bounded number of rows.
        let rows = unsafe { slice::from_raw_parts(page.rows, page.count) };
        let output = unsafe { slice::from_raw_parts_mut(output.cast::<MaybeUninit<Selection>>(), page.count) };
        state.project(page, rows, text, output)
    })
}

/// # Safety
/// A non-null pointer must come from create and must no longer be in use.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gh_rust_dashboard_listing_destroy(state: *mut ListingState) {
    if !state.is_null() {
        // SAFETY: The caller returns sole ownership of the original allocation.
        drop(unsafe { Box::from_raw(state) });
    }
}

#[cfg(test)]
mod tests;
