use super::*;

impl Viewer {
    pub(super) fn send_documents(&mut self, window: &Window, dark: bool, p: Palette) {
        let background = p.content;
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
            Section::Files | Section::Checks | Section::Comments | Section::Merge => {}
        }
    }
}
