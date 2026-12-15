use super::{DiffRevision, ViewerError};
use std::collections::{BTreeMap, BTreeSet};

/// The file catalog's GraphQL page size and the REST patch page size.
pub const FILE_PAGE_SIZE: usize = 100;
/// Maximum number of changed files retained by the viewer.
pub const FILE_LIMIT: usize = 3_000;

/// Metadata returned by GitHub's changed-file catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    pub additions: i64,
    pub deletions: i64,
    pub change_type: String,
    pub viewer_viewed_state: String,
}

/// One decoded response to the file catalog query.
#[derive(Debug)]
pub struct FileCatalogPage {
    pub revision: DiffRevision,
    pub changed_files: usize,
    pub files: Vec<ChangedFile>,
    pub has_next_page: bool,
    pub end_cursor: Option<String>,
}

/// A revision's changed files in catalog order, with their originating cursors.
#[derive(Debug)]
pub struct FileCatalog {
    pub revision: DiffRevision,
    pub changed_files: usize,
    files: Vec<ChangedFile>,
    positions: BTreeMap<String, (usize, Option<String>)>,
    truncated: bool,
}

impl FileCatalog {
    pub fn files(&self) -> &[ChangedFile] {
        &self.files
    }

    /// The file and the cursor used to request the page that supplied it.
    pub fn file(&self, path: &str) -> Option<(&ChangedFile, Option<&str>)> {
        let (index, after) = self.positions.get(path)?;
        Some((&self.files[*index], after.as_deref()))
    }

    /// Whether a completed catalog omitted some of the reported files.
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }
}

#[derive(Default)]
pub(super) struct CatalogLoad {
    pub catalog: Option<FileCatalog>,
    pub after: Option<String>,
    seen_cursors: BTreeSet<String>,
}

impl CatalogLoad {
    pub fn accept(&mut self, page: FileCatalogPage) -> Result<bool, ViewerError> {
        if page.files.len() > FILE_PAGE_SIZE {
            return Err(ViewerError::InvalidFilePage);
        }
        let next = if page.has_next_page {
            let cursor = page
                .end_cursor
                .filter(|cursor| !cursor.trim().is_empty())
                .ok_or(ViewerError::InvalidCursor)?;
            if self.seen_cursors.contains(&cursor) {
                return Err(ViewerError::InvalidCursor);
            }
            Some(cursor)
        } else {
            None
        };
        let catalog = self.catalog.get_or_insert_with(|| FileCatalog {
            revision: page.revision,
            changed_files: page.changed_files,
            files: Vec::new(),
            positions: BTreeMap::new(),
            truncated: false,
        });
        for file in page.files {
            if catalog.files.len() == FILE_LIMIT {
                break;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) =
                catalog.positions.entry(file.path.clone())
            {
                entry.insert((catalog.files.len(), self.after.clone()));
                catalog.files.push(file);
            }
        }

        // Bound cursor-only progress too, including empty or duplicate pages.
        let at_limit =
            catalog.files.len() == FILE_LIMIT || self.seen_cursors.len() + 1 == FILE_LIMIT;
        if next.is_none() || at_limit {
            catalog.truncated = next.is_some() || catalog.files.len() < catalog.changed_files;
            return Ok(true);
        }
        self.seen_cursors.extend(next.clone());
        self.after = next;
        Ok(false)
    }
}
