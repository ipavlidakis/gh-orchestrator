//! Title and reviewer edits, and the picker that prepares them.
use super::*;
use crate::picker::{Choice, Picker};
use crate::review::{
    Action, Attempt, Field, MetadataChange, MetadataEdit, MetadataReceipt, Phase, Target,
};

impl State {
    /// Whether GitHub lets the viewer change this field now.
    pub fn can_edit(&self, field: Field) -> bool {
        self.summary.as_ref().is_some_and(|summary| {
            summary.id.is_some()
                && summary.viewer_can_update == Some(true)
                && match field {
                    Field::Title => true,
                    // An author without the triage role cannot request reviewers.
                    Field::Reviewers => {
                        summary.state == "OPEN"
                            && summary.is_archived != Some(true)
                            && self.can_triage()
                    }
                }
        })
    }

    /// GitHub lets the triage role organize a pull request.
    pub(super) fn can_triage(&self) -> bool {
        self.can_write()
            || self
                .summary
                .as_ref()
                .and_then(|summary| summary.repository.as_ref())
                .is_some_and(|repository| repository.viewer_permission.as_deref() == Some("TRIAGE"))
    }

    /// The phase of the write that changes this field.
    pub fn edit_phase(&self, field: Field) -> Option<Phase> {
        self.writes
            .phase()
            .filter(|_| self.writes.pending_target() == Some(Target::Metadata(field)))
    }

    /// Replaces the title that the viewer saw. GitHub refuses it if that title changed.
    pub fn edit_title(&mut self, title: &str, expected: &str) -> Option<Attempt> {
        let title = title.trim();
        if title.is_empty() || title == expected {
            return None;
        }
        let body = self.summary.as_ref()?.body.clone();
        self.begin_edit(MetadataChange::Title {
            title: title.to_owned(),
            body,
            expected_title: expected.to_owned(),
        })
    }

    fn begin_edit(&mut self, change: MetadataChange) -> Option<Attempt> {
        let pull_request = self.summary.as_ref()?.id.clone()?;
        self.begin_action(Action::Metadata(MetadataEdit {
            pull_request,
            change,
        }))
    }

    /// Opens the picker. A selection that GitHub refused is still there.
    pub fn open_picker(&mut self, field: Field) -> bool {
        if !self.can_edit(field) || self.writes.phase().is_some() {
            return false;
        }
        if let Some(picker) = self.picker.as_mut().filter(|picker| picker.field == field) {
            picker.open = true;
            return true;
        }
        self.close_picker();
        let requested = self
            .summary
            .iter()
            .filter_map(|summary| summary.review_requests.as_ref())
            .flat_map(|page| &page.nodes)
            .filter_map(|request| {
                let mut choice = reviewer_choice(request.requested_reviewer.as_ref()?)?;
                // The runtime can add a request, but it cannot remove one.
                choice.locked = true;
                Some(choice)
            })
            .collect();
        self.picker = Some(Picker::new(field, requested));
        self.queue(Resource::Reviewers(String::new()), None);
        true
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
        self.active
            .retain(|resource, _| !matches!(resource, Resource::Reviewers(_)));
        self.errors
            .retain(|resource, _| !matches!(resource, Resource::Reviewers(_)));
    }

    pub fn search_picker(&mut self, query: String) {
        if let Some(picker) = &mut self.picker
            && picker.search(query.clone())
        {
            self.queue(Resource::Reviewers(query), None);
        }
    }

    /// Loads the next page, or tries a failed search again.
    pub fn load_choices(&mut self) {
        if let Some(picker) = &self.picker {
            let next = picker.paging.next.clone();
            self.queue(Resource::Reviewers(picker.query().to_owned()), next);
        }
    }

    pub(super) fn accept_reviewers(
        &mut self,
        query: &str,
        first: bool,
        page: Page<RequestedReviewer>,
    ) -> Result<(), &'static str> {
        let author = self
            .summary
            .as_ref()
            .and_then(|summary| summary.author.as_ref())
            .map(|author| author.login.clone());
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| picker.query() == query)
        else {
            return Ok(());
        };
        let info = page.page_info;
        if !picker
            .paging
            .accept(first, info.has_next_page, info.end_cursor, PAGE_LIMIT)
        {
            return Err("GitHub returned an invalid continuation.");
        }
        // GitHub does not let an author review their own pull request.
        let choices = page
            .nodes
            .iter()
            .filter_map(reviewer_choice)
            .filter(|choice| Some(&choice.title) != author.as_ref());
        picker.add(choices, first);
        Ok(())
    }

    /// Sends the selected changes once.
    pub fn submit_picker(&mut self) -> Option<Attempt> {
        let users = self.picker.as_ref()?.difference().added;
        if users.is_empty() {
            return None;
        }
        let attempt = self.begin_edit(MetadataChange::Reviewers { users })?;
        if let Some(picker) = &mut self.picker {
            picker.open = false;
        }
        Some(attempt)
    }

    pub(super) fn apply_metadata(&mut self, receipt: MetadataReceipt) {
        // A summary read that started earlier cannot bring the old value back.
        self.restart(Resource::Summary);
        if matches!(receipt, MetadataReceipt::Reviewers(_)) {
            self.close_picker();
        }
        let Some(summary) = &mut self.summary else {
            return;
        };
        match receipt {
            MetadataReceipt::Title(text) => {
                summary.title = text.title;
                summary.body = text.body;
                summary.body_html = text.body_html;
            }
            MetadataReceipt::Reviewers(update) => {
                summary.review_requests = Some(update.review_requests);
            }
        }
    }
}

fn reviewer_choice(reviewer: &RequestedReviewer) -> Option<Choice> {
    Some(Choice {
        id: reviewer.id.clone()?,
        title: reviewer.login.clone()?,
        detail: reviewer.name.clone().filter(|name| !name.is_empty()),
        avatar: reviewer.avatar_url.clone(),
        locked: false,
    })
}
