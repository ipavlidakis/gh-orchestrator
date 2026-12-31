//! The unmodified lines that the person opened in the files of one head commit.
use super::*;
use crate::native_diff::{FileDiff, Reveals, Toward};
use std::sync::Arc;

/// The text must fit in one message to the app.
const FILE_LIMIT: u64 = 768 * 1024;

#[derive(Default)]
pub struct Expansion {
    pub reveals: Reveals,
    /// The new version of the file, once it agreed with the patch.
    pub text: Option<Arc<str>>,
    /// The gap and the direction that wait for the file.
    pub waiting: Option<(usize, Toward)>,
    /// Changes with each new state.
    pub version: u64,
}

/// The reply of `fileText`. All of it is absent for a path that the commit does not have.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Blob {
    text: Option<String>,
    is_binary: Option<bool>,
    is_truncated: Option<bool>,
    byte_size: Option<u64>,
}

impl State {
    /// The read of a file, while it runs or after it failed.
    pub fn file_text_read(&self, path: &str) -> Option<Resource> {
        let head = &self.revision.as_ref()?.head_ref_oid;
        Some(Resource::FileText(path.into(), head.clone()))
    }

    /// Shows more lines of a gap. The first press reads the file; a press while it reads does
    /// nothing, and a press after a failure reads it again.
    pub fn expand_lines(&mut self, path: &str, gap: usize, toward: Toward) {
        let Some(read) = self.file_text_read(path) else {
            return;
        };
        if self.ended || self.loading(&read) {
            return;
        }
        let expansion = self.expansions.entry(path.into()).or_default();
        if expansion.text.is_some() {
            expansion.reveals.entry(gap).or_default().grow(toward);
        } else {
            expansion.waiting = Some((gap, toward));
            self.queue(read, None);
        }
        self.expansion_changed(path);
    }

    pub(super) fn expansion_changed(&mut self, path: &str) {
        self.serial += 1;
        if let Some(expansion) = self.expansions.get_mut(path) {
            expansion.version = self.serial;
        }
        self.files_version += 1;
    }

    pub(super) fn accept_file_text(
        &mut self,
        path: &str,
        value: Value,
    ) -> Result<(), &'static str> {
        let blob: Blob = super::reads::decode(value)?;
        if blob.is_binary == Some(true) {
            return Err("This is a binary file.");
        }
        if blob.is_truncated == Some(true) || blob.byte_size.unwrap_or(0) > FILE_LIMIT {
            return Err("The file is too large to show more lines.");
        }
        let text = blob
            .text
            .ok_or("GitHub did not send the text of this file.")?;
        let patch = self
            .patches
            .iter()
            .find(|patch| patch.filename == path)
            .and_then(|patch| patch.patch.as_deref())
            .and_then(FileDiff::parse)
            .ok_or("The diff of this file is not loaded.")?;
        patch
            .expanded(&text, &Reveals::default())
            .ok_or("The file does not agree with the diff.")?;
        let Some(expansion) = self.expansions.get_mut(path) else {
            return Ok(());
        };
        // ponytail: each opened file stays in memory until the head changes. Drop the text of
        // unviewed files if reviews open hundreds of large ones.
        expansion.text = Some(text.into());
        if let Some((gap, toward)) = expansion.waiting.take() {
            expansion.reveals.entry(gap).or_default().grow(toward);
        }
        self.expansion_changed(path);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
