//! "Collapse all files" and "Expand all files".
use super::*;

impl State {
    /// True if no file of the diff shows its lines.
    pub fn all_collapsed(&self, paths: &[String]) -> bool {
        let shown: BTreeSet<_> = paths.iter().collect();
        let mut files = self.files.rows.iter();
        !shown.is_empty()
            && files.all(|file| !shown.contains(&file.path) || self.is_collapsed(file))
    }

    pub fn collapse_all(&mut self) {
        self.expanded.clear();
        self.collapsed = self
            .files
            .rows
            .iter()
            .map(|file| file.path.clone())
            .collect();
        self.files_version += 1;
    }

    /// A file whose patch is not here yet stays as it is, so that it does not wait for one.
    pub fn expand_all(&mut self) {
        self.collapsed.clear();
        self.expanded = self
            .patches
            .iter()
            .map(|patch| patch.filename.clone())
            .collect();
        self.files_version += 1;
    }
}
