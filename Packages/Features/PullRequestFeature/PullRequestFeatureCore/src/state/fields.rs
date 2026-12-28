//! The pull request fields in the page header and the sidebar: reads, rights and edits.
use super::*;
use crate::picker::{Picker, Source};
use crate::review::{Attempt, Edit, Field, MetadataEdit, MetadataReceipt, Phase};
use metadata::{MetadataRead, ProjectItem};

impl Read {
    pub(super) fn metadata_operation(&self) -> (&'static str, Value) {
        let after = self.after.as_deref();
        let read = match &self.resource {
            Resource::ReviewRequests => MetadataRead::ReviewRequests,
            Resource::Choices(source, query) => source.read(query, after),
            _ => MetadataRead::ProjectItems,
        };
        let (tag, fields, _) = read.operation();
        (tag, fields)
    }
}

impl State {
    /// Reads the values that the summary does not have.
    pub(super) fn load_metadata(&mut self) {
        for (resource, loaded) in [
            (Resource::ReviewRequests, self.review_requests.is_some()),
            (Resource::ProjectItems, self.project_items.is_some()),
        ] {
            if !loaded && !self.errors.contains_key(&resource) {
                self.queue(resource, None);
            }
        }
    }

    pub(super) fn accept_metadata(
        &mut self,
        read: &Read,
        first: bool,
        value: Value,
    ) -> Result<(), &'static str> {
        match &read.resource {
            Resource::ReviewRequests => self.review_requests = Some(reads::decode(value)?),
            Resource::ProjectItems => self.project_items = Some(reads::decode(value)?),
            Resource::Choices(source, query) => {
                self.accept_choices(*source, query, first, value)?;
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether this window can read teams, and so change every review request.
    pub fn reads_teams(&self) -> bool {
        self.review_requests.is_some() && !self.errors.contains_key(&Resource::ReviewRequests)
    }

    /// The review requests, with team names when the token can read them.
    pub fn current_requests(&self) -> Option<&Page<ReviewRequest>> {
        let requests = self.review_requests.as_ref();
        requests
            .filter(|_| self.reads_teams())
            .map(|requests| &requests.review_requests)
            .or(self.summary.as_ref()?.review_requests.as_ref())
    }

    /// Whether GitHub lets the viewer change this field now.
    pub fn can_edit(&self, field: Field) -> bool {
        // A new set must not drop values that this window never read.
        fn complete<T>(page: &Option<Page<T>>) -> bool {
            page.as_ref()
                .is_some_and(|page| !page.page_info.has_next_page)
        }
        let Some(summary) = self.summary.as_ref().filter(|summary| summary.id.is_some()) else {
            return false;
        };
        match field {
            Field::Title => summary.viewer_can_update == Some(true),
            Field::Reviewers => summary.state == "OPEN" && summary.can_request_reviewers(),
            Field::Assignees => summary.can_assign() && complete(&summary.assignees),
            Field::Labels => summary.can_label() && complete(&summary.labels),
            Field::Milestone => summary.can_set_milestone(),
            // GitHub has no flag for this. Its sidebar asks for the same role.
            Field::Projects => {
                summary.can_set_milestone()
                    && self.project_items.is_some()
                    && !self.errors.contains_key(&Resource::ProjectItems)
            }
            Field::Status => self
                .project_items
                .iter()
                .flat_map(|page| &page.nodes)
                .any(ProjectItem::can_set_status),
        }
    }

    pub(super) fn project_item(&self, id: &str) -> Option<&ProjectItem> {
        let items = &self.project_items.as_ref()?.nodes;
        items.iter().find(|item| item.id == id)
    }

    pub(super) fn allows_edit(&self, edit: &MetadataEdit) -> bool {
        let item = edit.item().map(|id| self.project_item(id));
        self.can_edit(edit.field())
            && match (edit.field(), item) {
                (Field::Status, item) => item.flatten().is_some_and(ProjectItem::can_set_status),
                (_, Some(item)) => item.is_some_and(|item| item.project.viewer_can_update),
                _ => true,
            }
    }

    /// GitHub lets the triage role organize a pull request.
    pub(super) fn can_triage(&self) -> bool {
        self.can_write()
            || self
                .summary
                .as_ref()
                .and_then(|summary| summary.repository.as_ref())
                .filter(|repository| repository.is_archived != Some(true))
                .is_some_and(|repository| repository.viewer_permission.as_deref() == Some("TRIAGE"))
    }

    /// The phase of the write that changes this field, or this project item.
    pub fn edit_phase(&self, field: Field, item: Option<&str>) -> Option<Phase> {
        let (edit, phase) = self.writes.pending_metadata()?;
        let matches = match item {
            Some(_) => edit.item() == item,
            None => edit.field() == field && edit.item().is_none(),
        };
        matches.then_some(phase)
    }

    /// Replaces the title that the viewer saw. GitHub refuses it if that title changed.
    pub fn edit_title(&mut self, title: &str, expected: &str) -> Option<Attempt> {
        let title = title.trim();
        if title.is_empty() || title == expected {
            return None;
        }
        let body = self.summary.as_ref()?.body.clone();
        self.begin_edit(Edit::Title {
            title: title.to_owned(),
            body,
            expected_title: expected.to_owned(),
        })
    }

    pub(super) fn begin_edit(&mut self, edit: Edit) -> Option<Attempt> {
        let pull_request = self.summary.as_ref()?.id.clone()?;
        self.begin_action(crate::review::Action::Metadata(MetadataEdit {
            pull_request,
            edit,
        }))
    }

    pub(super) fn apply_metadata(&mut self, edit: &MetadataEdit, receipt: MetadataReceipt) {
        // The projects are not part of the summary.
        if let MetadataReceipt::Project(update) = receipt {
            // A read that started earlier cannot bring the old value back.
            self.active.remove(&Resource::ProjectItems);
            if let Some(items) = &mut self.project_items {
                let place = items.nodes.iter().position(|item| match edit.item() {
                    Some(id) => item.id == id,
                    None => item.project.id == update.project_id,
                });
                match (place, update.item) {
                    (Some(place), Some(item)) => items.nodes[place] = item,
                    (None, Some(item)) => items.nodes.push(item),
                    (Some(place), None) => {
                        items.nodes.remove(place);
                    }
                    (None, None) => {}
                }
            }
            if let Some(picker) = &mut self.picker
                && picker.field == Field::Projects
                && edit.field() == Field::Projects
            {
                picker.settle(&update.project_id, edit.item().is_none());
            }
            let done = self.picker.as_ref().is_some_and(|picker| {
                picker.field == edit.field() && picker.difference() == Default::default()
            });
            if done || edit.field() == Field::Status {
                self.close_picker();
            }
            return;
        }
        self.restart(Resource::Summary);
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.field == edit.field())
        {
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
                summary.review_requests = Some(update.review_requests.clone());
                if matches!(edit.edit, Edit::Sidebar(_)) {
                    self.active.remove(&Resource::ReviewRequests);
                    self.review_requests = Some(update);
                }
            }
            MetadataReceipt::Values(values) => {
                summary.assignees = Some(values.assignees);
                summary.labels = Some(values.labels);
                summary.milestone = values.milestone;
            }
            MetadataReceipt::Project(_) => {}
        }
    }

    /// The lists that supply the choices of the open picker.
    pub(super) fn sources(&self, field: Field) -> Vec<Source> {
        match field {
            Field::Reviewers if self.reads_teams() => vec![Source::Users, Source::Teams],
            Field::Reviewers | Field::Assignees => vec![Source::Users],
            Field::Labels => vec![Source::Labels],
            Field::Milestone => vec![Source::Milestones],
            Field::Projects => vec![Source::RepositoryProjects, Source::OwnerProjects],
            Field::Title | Field::Status => Vec::new(),
        }
    }

    pub fn close_picker(&mut self) {
        self.picker = None;
        self.active
            .retain(|resource, _| !matches!(resource, Resource::Choices(..)));
        self.errors
            .retain(|resource, _| !matches!(resource, Resource::Choices(..)));
    }

    pub(super) fn show_picker(&mut self, picker: Picker) {
        self.close_picker();
        self.picker = Some(picker);
    }
}
