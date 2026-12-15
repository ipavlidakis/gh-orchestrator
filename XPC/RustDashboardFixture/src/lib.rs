use std::collections::HashSet;
use std::mem::MaybeUninit;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::str;

// Keep the pilot archive dependency-free while compiling the same pure row projector.
#[path = "../../../Packages/RustGitHubCore/src/dashboard/projection.rs"]
mod projection;

use projection::{
    Check, MAX_KEY_TEXT, MAX_MATCHES, MAX_PAGE_ROWS, Mergeable, Projection, ProjectionError,
    Review, RowInput,
};

const MAX_PAGE_TEXT: usize = 1 << 20;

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

#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    include: u8,
    retain_head: u8,
    review: u8,
    mergeable: u8,
    checks: u8,
}

impl From<projection::Selection> for Selection {
    fn from(selection: projection::Selection) -> Self {
        Self {
            include: u8::from(selection.include),
            retain_head: u8::from(selection.retain_head),
            review: match selection.review {
                Review::None => 0,
                Review::Required => 1,
                Review::Approved => 2,
                Review::ChangesRequested => 3,
            },
            mergeable: match selection.mergeable {
                Mergeable::Unknown => 0,
                Mergeable::Mergeable => 1,
                Mergeable::Conflicting => 2,
            },
            checks: match selection.checks {
                Check::None => 0,
                Check::Unavailable => 1,
                Check::Pending => 2,
                Check::Passing => 3,
                Check::Failing => 4,
            },
        }
    }
}

impl Default for Selection {
    fn default() -> Self {
        projection::Selection::default().into()
    }
}

impl From<ProjectionError> for Status {
    fn from(error: ProjectionError) -> Self {
        match error {
            ProjectionError::Bounds => Self::Bounds,
            ProjectionError::NullRow => Self::NullRow,
            ProjectionError::Repository => Self::Repository,
            ProjectionError::RequiredFields => Self::RequiredFields,
            ProjectionError::Number => Self::Number,
        }
    }
}

#[derive(Default)]
pub struct ListingState {
    projection: Projection,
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
            let read = |span: Text| span.read(text).map_err(|_| ProjectionError::Bounds);
            let projected = self.projection.select(RowInput {
                number: row.number,
                repository_key: read(row.repository_key),
                head: read(row.head),
                commit_oid: read(row.commit_oid),
                rollup_state: read(row.rollup_state),
                review_decision: read(row.review_decision),
                mergeable: read(row.mergeable),
                is_null: row.is_null != 0,
                is_pull_request: row.is_pull_request != 0,
                is_forbidden: row.is_forbidden != 0,
                is_head_withheld: row.is_head_withheld != 0,
                are_checks_withheld: row.are_checks_withheld != 0,
                has_required_fields: row.has_required_fields != 0,
                rollup_is_absent: row.rollup_is_absent != 0,
            })?;
            selected.write(projected.into());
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
