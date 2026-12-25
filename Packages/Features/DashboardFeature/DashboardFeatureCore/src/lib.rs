#![forbid(unsafe_code)]

use gh_models::dashboard::{
    DashboardRow, DashboardStatus, RepositorySection, compare_numbered_names, sort_rows,
    sort_sections,
};
use gh_settings::{Repository, Settings};
use std::collections::BTreeMap;

pub struct DashboardState {
    revision: u64,
    rows: Option<Vec<DashboardRow>>,
    status: DashboardStatus,
    before_loading: DashboardStatus,
}

impl Default for DashboardState {
    fn default() -> Self {
        Self {
            revision: 0,
            rows: None,
            status: DashboardStatus::Idle,
            before_loading: DashboardStatus::Idle,
        }
    }
}

impl DashboardState {
    pub fn status(&self) -> &DashboardStatus {
        &self.status
    }

    pub fn has_snapshot(&self) -> bool {
        self.rows.is_some()
    }

    pub fn clear(&mut self) {
        self.rows = None;
        self.status = DashboardStatus::Idle;
    }

    pub fn set_status(&mut self, status: DashboardStatus) {
        self.status = status;
    }

    /// Advances only when a new scoped snapshot has been accepted.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn set_rows(&mut self, rows: Vec<DashboardRow>) {
        self.rows = Some(rows);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn retire_references(&mut self) {
        // Display rows can outlive a subscription, but its targets cannot.
        for row in self.rows.iter_mut().flatten() {
            row.reference = None;
        }
    }

    pub fn begin_loading(&mut self) {
        if self.status != DashboardStatus::Loading {
            self.before_loading = std::mem::replace(&mut self.status, DashboardStatus::Loading);
        }
    }

    pub fn status_after_cancel(&self) -> DashboardStatus {
        if self.status == DashboardStatus::Loading {
            self.before_loading.clone()
        } else {
            self.status.clone()
        }
    }

    pub fn seed_last_good(&mut self, rows: Vec<DashboardRow>) {
        if self.rows.is_none() && !rows.is_empty() {
            self.rows = Some(rows);
        }
    }

    pub fn visible_rows<'a>(&'a self, settings: &'a Settings) -> Vec<&'a DashboardRow> {
        self.visible_sections(settings)
            .into_iter()
            .flat_map(|section| section.rows)
            .collect()
    }

    pub fn visible_sections<'a>(&'a self, settings: &'a Settings) -> Vec<RepositorySection<'a>> {
        self.visible_sections_with(settings, compare_numbered_names)
    }

    /// Projects the same filtered rows using the host's natural name ordering.
    pub fn visible_sections_with<'a>(
        &'a self,
        settings: &'a Settings,
        compare_names: impl Fn(&str, &str) -> std::cmp::Ordering + Copy,
    ) -> Vec<RepositorySection<'a>> {
        let mut groups = BTreeMap::<String, RepositorySection<'_>>::new();
        for row in self.filtered_rows(settings) {
            let repository = &row.address.repository;
            groups
                .entry(repository.id())
                .or_insert_with(|| RepositorySection {
                    repository,
                    rows: Vec::new(),
                })
                .rows
                .push(row);
        }
        let mut sections: Vec<_> = groups.into_values().collect();
        for section in &mut sections {
            sort_rows(&mut section.rows, settings.pull_request_sort, compare_names);
        }
        sort_sections(&mut sections, settings.repository_sort, compare_names);
        sections
    }

    pub fn filtered_rows<'a>(
        &'a self,
        settings: &'a Settings,
    ) -> impl Iterator<Item = &'a DashboardRow> {
        let focus = &settings.focus;
        self.rows.iter().flatten().filter(move |row| {
            focus
                .as_ref()
                .is_none_or(|id| row.address.repository.id() == *id)
        })
    }

    /// Includes the saved focus even before discovery yields matching rows.
    pub fn available_repositories(&self, settings: &Settings) -> Vec<Repository> {
        let mut repositories = BTreeMap::new();
        let candidates = settings
            .repositories
            .iter()
            .cloned()
            .chain(
                self.rows
                    .iter()
                    .flatten()
                    .map(|row| row.address.repository.clone()),
            )
            .chain(settings.focus.as_deref().and_then(Repository::parse));
        for repository in candidates {
            repositories.entry(repository.id()).or_insert(repository);
        }
        repositories.into_values().collect()
    }
}
