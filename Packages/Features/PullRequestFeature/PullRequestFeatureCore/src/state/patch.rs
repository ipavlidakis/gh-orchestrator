use super::*;

impl State {
    pub fn focus_file(&mut self, path: String) {
        if !self.files.rows.iter().any(|file| file.path == path) {
            return;
        }
        self.pending = None;
        self.navigation += 1;
        self.card_focus = None;
        self.selected = Some(FileFocus { path, lines: None });
        self.load_selected_patch();
    }

    /// The person folded the file, or viewed it and did not open it again.
    pub fn is_folded(&self, file: &File) -> bool {
        self.collapsed.contains(&file.path)
            || (!self.expanded.contains(&file.path) && file.viewer_viewed_state == "VIEWED")
    }

    /// Selects the file that Files changed opens at, so that its diff is read. A link or a
    /// choice of the person wins.
    pub fn start_at(&mut self, path: &str) {
        let selected = self.selected.as_ref();
        if self.navigation > 0
            || self.pending.is_some()
            || selected.is_some_and(|selected| selected.path == path)
        {
            return;
        }
        self.selected = Some(FileFocus {
            path: path.into(),
            lines: None,
        });
        self.files_version += 1;
        self.load_selected_patch();
    }

    pub fn is_collapsed(&self, file: &File) -> bool {
        if self.is_folded(file) {
            return true;
        }
        if self.expanded.contains(&file.path) {
            return false;
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|selection| selection.path == file.path)
        {
            return false;
        }
        !self.patches.iter().any(|patch| patch.filename == file.path)
    }

    pub fn toggle_file(&mut self, path: &str) {
        let Some(file) = self.files.rows.iter().find(|file| file.path == path) else {
            return;
        };
        if self.is_collapsed(file) {
            self.collapsed.remove(path);
            self.expanded.insert(path.to_owned());
            self.focus_file(path.to_owned());
        } else {
            self.expanded.remove(path);
            self.collapsed.insert(path.to_owned());
        }
        self.files_version += 1;
    }

    pub fn retry_patch(&mut self) {
        if self.errors.contains_key(&Resource::Patch) {
            self.load_patch(true);
        }
    }

    pub(super) fn load_selected_patch(&mut self) {
        self.load_patch(false);
    }

    fn load_patch(&mut self, retry: bool) {
        if self.section != Section::Files
            || self.patch_finished
            || self.files.refresh.is_some()
            || (!retry && self.errors.contains_key(&Resource::Patch))
            || self.loading(&Resource::Patch)
        {
            return;
        }
        let Some(revision) = self.revision.clone() else {
            return;
        };
        // A transfer can pause when a Conversation tab takes over.
        if let Some(transfer) = &self.patch_transfer {
            let page = transfer.page.clone();
            let offset = transfer.bytes.len();
            self.enqueue(Resource::Patch, None, Some(page), offset);
            return;
        }
        let has_selected_patch = self.selected.as_ref().is_none_or(|selected| {
            self.collapsed.contains(&selected.path)
                || self
                    .patches
                    .iter()
                    .any(|patch| patch.filename == selected.path)
        });
        let refresh = self.patch_pages < self.patch_refresh_pages;
        if has_selected_patch && !refresh && !retry {
            return;
        }
        let number = self.patch_pages + 1;
        if number > self.changed_files.div_ceil(100).min(CATALOG_LIMIT) {
            return;
        }
        let page = PatchPage {
            id: Uuid::new_v4(),
            number,
            revision,
        };
        self.patch_transfer = Some(Transfer {
            page: page.clone(),
            bytes: Vec::new(),
        });
        self.enqueue(Resource::Patch, None, Some(page), 0);
    }

    pub(super) fn accept_patch(
        &mut self,
        read: &Read,
        chunk: PatchChunk,
    ) -> Result<(), &'static str> {
        let Some(transfer) = &mut self.patch_transfer else {
            return Ok(());
        };
        let bytes = patch_bytes(&chunk.bytes).ok_or("The patch arrived in an invalid format.")?;
        let end = read.offset + bytes.len();
        if chunk.page != transfer.page
            || read.offset != transfer.bytes.len()
            || self.revision.as_ref() != Some(&chunk.page.revision)
            || end > TRANSFER_LIMIT
            || chunk
                .next_offset
                .is_some_and(|next| next != end || next >= TRANSFER_LIMIT)
        {
            return Err("The patch no longer belongs to the displayed revision.");
        }
        transfer.bytes.extend(bytes);
        if let Some(next) = chunk.next_offset {
            if self.section == Section::Files {
                self.enqueue(Resource::Patch, None, Some(chunk.page), next);
            }
            return Ok(());
        }
        let transfer = self.patch_transfer.take().unwrap();
        let nodes: Vec<Patch> = serde_json::from_slice(&transfer.bytes)
            .map_err(|_| "The patch could not be decoded.")?;
        let count = nodes.len();
        if count > 100 {
            return Err("GitHub returned too many patches in a page.");
        }
        let replacing = self.patch_refresh_pages > 0;
        let total = if replacing {
            &mut self.replacement_bytes
        } else {
            &mut self.patch_bytes
        };
        if *total + transfer.bytes.len() > PATCH_LIMIT {
            return Err("The loaded diffs reached their memory limit.");
        }
        *total += transfer.bytes.len();
        let patches = if replacing {
            &mut self.patch_replacement
        } else {
            &mut self.patches
        };
        patches.extend(nodes);
        self.patch_pages += 1;
        self.patch_finished =
            count < 100 || self.patch_pages >= self.changed_files.div_ceil(100).min(CATALOG_LIMIT);
        if replacing && (self.patch_pages >= self.patch_refresh_pages || self.patch_finished) {
            self.patches = std::mem::take(&mut self.patch_replacement);
            self.patch_bytes = self.replacement_bytes;
            self.patch_data_epoch += 1;
            self.patch_refresh_pages = 0;
            self.replacement_bytes = 0;
        }
        self.files_version += 1;
        self.load_selected_patch();
        Ok(())
    }
}
