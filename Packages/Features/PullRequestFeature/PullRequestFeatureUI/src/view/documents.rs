use super::*;

fn files_stamp(
    state: &State,
    sidebar_epoch: u64,
    dark: bool,
) -> (u64, u64, u64, u64, bool, bool, bool) {
    (
        state.file_document,
        state.files_version,
        state.navigation,
        sidebar_epoch,
        dark,
        document::can_comment(state) && state.file_actions_available(),
        state.file_viewed_available(),
    )
}

impl Viewer {
    pub(super) fn send_documents(&mut self, window: &Window, dark: bool, p: Palette) {
        let background = p.content;
        if let Some(sent) = self.files_sent
            && sent.stamp.0 != self.state.file_document
        {
            (self.host.retire_file_document)(self.id, sent.stamp.0);
            self.files_sent = None;
            self.sidebar.visible_file = None;
        }
        match self.state.section {
            Section::Conversation => {
                let stamp = (
                    self.state.conversation_version,
                    self.state.comment_navigation,
                    dark,
                );
                let card = self.status_card(p);
                let rows_sent =
                    matches!(&self.conversation_sent, Some((sent, _)) if *sent == stamp);
                let card_sent = matches!(&self.conversation_sent, Some((_, sent)) if *sent == card);
                if !rows_sent || !card_sent {
                    // Without rows, the document only replaces its status card.
                    let mut value = if rows_sent {
                        serde_json::json!({})
                    } else {
                        document::conversation(&self.state, dark, self.host.relative_time)
                    };
                    // Cards cover the timeline rail with the panel's own colour.
                    value["background"] = (u32::from(background) >> 8).into();
                    value["status"] = card.clone();
                    (self.host.document)(window, self.id, 0, self.conversation_document, &value);
                    self.conversation_sent = Some((stamp, card));
                }
            }
            #[cfg(feature = "native-diff-trial")]
            Section::Files if self.shows_native_diff => {}
            Section::Files => {
                let stamp = files_stamp(&self.state, self.sidebar.epoch(), dark);
                if self.files_sent.is_none_or(|sent| sent.stamp != stamp) {
                    let data_epochs = (self.state.file_data_epoch, self.state.patch_data_epoch);
                    let files = self.state.files.rows.len();
                    let patches = self.state.patches.len();
                    let incremental = self.files_sent.filter(|sent| {
                        sent.stamp.0 == stamp.0
                            && sent.data_epochs == data_epochs
                            && sent.files <= files
                            && sent.patches <= patches
                    });
                    let changes = document::FileChanges {
                        reset: incremental.is_none(),
                        file_offset: incremental.map_or(0, |sent| sent.files),
                        patch_offset: incremental.map_or(0, |sent| sent.patches),
                    };
                    let mut value = document::files(
                        &self.state,
                        &self.sidebar.paths,
                        dark,
                        changes,
                        self.style,
                        self.wraps,
                        self.host.relative_time,
                    );
                    // Pinned native headers cover the code with the panel's own colour.
                    value["options"]["stickyHeaders"] = true.into();
                    value["options"]["background"] = (u32::from(background) >> 8).into();
                    (self.host.document)(window, self.id, 1, self.state.file_document, &value);
                    self.files_sent = Some(FilesSent {
                        stamp,
                        data_epochs,
                        files,
                        patches,
                    });
                }
            }
            Section::Checks | Section::Comments | Section::Merge => {}
        }
    }
}

#[cfg(all(test, feature = "render-fixture"))]
mod tests {
    use super::*;

    #[test]
    fn files_stamp_changes_when_a_delayed_summary_enables_line_comments() {
        let mut state = State::new(
            Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap(),
        );
        let summary = state
            .drain()
            .into_iter()
            .find(|read| read.resource == Resource::Summary)
            .unwrap();
        let initial = files_stamp(&state, 0, false);
        assert!(!document::can_comment(&state));
        let value = pull_request_feature_core::fixture::response(&summary);
        state.complete(summary, Ok(value));
        assert!(document::can_comment(&state));
        assert_ne!(files_stamp(&state, 0, false), initial);
    }
}
