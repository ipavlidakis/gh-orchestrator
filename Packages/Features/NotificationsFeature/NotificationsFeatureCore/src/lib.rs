#![forbid(unsafe_code)]

mod notice;
mod schedule;
use gh_backend::settings::CHECK_PREFIX;
pub use gh_backend::settings::{Catalog, Query, Workflow};
use gh_settings::{NotificationRule, NotificationTrigger, Repository, Settings, SettingsChange};
pub use notice::{Notice, escape_markup};
pub use schedule::{Configuration, Schedule, too_many_rules};
use std::collections::BTreeMap;

pub enum Load {
    Queued(u64),
    Submitted(u64),
    WaitingForBackend(Query),
    Loaded(Catalog),
    Failed(String),
}

#[derive(Default)]
pub struct Pane {
    query: String,
    selection: Option<String>,
    confirm_removal: Option<Repository>,
    job_workflow: Option<String>,
    showing_workflows: bool,
    showing_jobs: bool,
    catalogs: BTreeMap<String, Load>,
    sequence: u64,
}

#[derive(Clone, Default)]
pub enum Permission {
    #[default]
    Checking,
    Needed,
    Denied,
    Allowed,
    Quiet,
    Session,
    Unknown,
    Failed(String),
}

#[derive(Clone)]
pub enum Edit {
    Watch,
    Trigger(NotificationTrigger),
    Workflow(String),
    AllWorkflows,
    Job(String, String),
    AllJobs(String),
}

impl Edit {
    pub fn change(self, repo: &Repository, settings: &Settings) -> Option<SettingsChange> {
        NotificationRule::edit(settings, repo, |rule| {
            if matches!(self, Self::Watch) {
                rule.enabled = !rule.enabled;
                return;
            }
            if !rule.enabled {
                return;
            }
            match self {
                Self::Watch => unreachable!(),
                Self::Trigger(trigger) => {
                    if !rule.triggers.remove(&trigger) {
                        rule.triggers.insert(trigger);
                    }
                }
                Self::Workflow(name) => rule.toggle_workflow(&name),
                Self::AllWorkflows => rule.workflows.clear(),
                Self::Job(workflow, name) => rule.toggle_job(&workflow, &name),
                Self::AllJobs(workflow) => rule.clear_jobs(&workflow),
            }
        })
    }
}

#[derive(Clone)]
pub enum Action {
    FocusSearch,
    RequestPermission,
    SystemSettings,
    Load(Query),
    Select(Repository),
    Add(Repository),
    ConfirmRemoval(Repository),
    CancelRemoval,
    Remove(Repository),
    SelectWorkflow(String),
    ToggleWorkflows,
    ToggleJobs,
    RepositoryMenu(Repository),
    Edit(Repository, Edit),
}

impl Pane {
    pub fn search(&mut self, value: &str) -> Option<Query> {
        self.query = value.trim().to_owned();
        // A check applies only to the text that requested it.
        let check = named_repository(&self.query).map(|repo| Query::Repository(repo).key());
        self.catalogs
            .retain(|key, _| !key.starts_with(CHECK_PREFIX) || Some(key) == check.as_ref());
        (!self.query.is_empty() && !self.catalogs.contains_key("")).then_some(Query::Repositories)
    }

    pub fn search_text(&self) -> &str {
        &self.query
    }

    pub fn matches_search(&self, repo: &Repository) -> bool {
        repo.id().contains(&self.query.to_lowercase())
    }

    /// The repository that the search text names, unless it is already configured or listed.
    pub fn offered_repository(&self, settings: &Settings) -> Option<Repository> {
        let repo = named_repository(&self.query)?;
        let same = |other: &Repository| other.id() == repo.id();
        let listed = matches!(
            self.catalog(""),
            Some(Load::Loaded(Catalog::Repositories(rows))) if rows.iter().any(same)
        );
        (!listed && !settings.repositories.iter().any(same)).then_some(repo)
    }

    pub fn apply(&mut self, action: Action, settings: &Settings) -> Option<SettingsChange> {
        let selected = match action {
            Action::Select(repo) => repo,
            Action::Add(repo) => {
                if settings
                    .repositories
                    .iter()
                    .any(|saved| saved.id() == repo.id())
                {
                    return None;
                }
                self.selection = Some(repo.id());
                self.job_workflow = None;
                let mut repositories = settings.repositories.clone();
                repositories.push(repo);
                return Some(SettingsChange::Repositories(repositories));
            }
            Action::ConfirmRemoval(repo) => {
                if settings
                    .repositories
                    .iter()
                    .any(|saved| saved.id() == repo.id())
                {
                    self.confirm_removal = Some(repo);
                }
                return None;
            }
            Action::CancelRemoval => {
                self.confirm_removal = None;
                return None;
            }
            Action::Remove(repo) => {
                if self.confirm_removal.as_ref() != Some(&repo) {
                    return None;
                }
                self.confirm_removal = None;
                let id = repo.id();
                if self
                    .selected(settings)
                    .is_some_and(|selected| selected.id() == id)
                {
                    self.selection = None;
                    self.job_workflow = None;
                }
                self.catalogs
                    .retain(|key, _| *key != id && !key.starts_with(&format!("{id}/")));
                return Some(SettingsChange::Repositories(
                    settings
                        .repositories
                        .iter()
                        .filter(|saved| saved.id() != id)
                        .cloned()
                        .collect(),
                ));
            }
            Action::ToggleWorkflows => {
                self.showing_workflows = !self.showing_workflows;
                return None;
            }
            Action::ToggleJobs => {
                self.showing_jobs = !self.showing_jobs;
                return None;
            }
            Action::SelectWorkflow(name) => {
                self.job_workflow = Some(name);
                return None;
            }
            Action::Edit(repo, edit) => {
                return (self.selected(settings) == Some(&repo))
                    .then(|| edit.change(&repo, settings))
                    .flatten();
            }
            _ => return None,
        };
        self.selection = Some(selected.id());
        self.job_workflow = None;
        None
    }

    pub fn selected<'a>(&self, settings: &'a Settings) -> Option<&'a Repository> {
        settings
            .repositories
            .iter()
            .find(|repo| Some(repo.id()) == self.selection)
            .or_else(|| settings.repositories.first())
    }

    pub fn selected_workflows(&self, settings: &Settings) -> Option<Query> {
        let repo = self.selected(settings)?;
        let rule = NotificationRule::for_repository(settings, repo);
        (rule.enabled && !self.catalogs.contains_key(&repo.id()))
            .then(|| Query::Workflows(repo.clone()))
    }

    pub fn selected_jobs(&self, settings: &Settings) -> Option<Query> {
        let repo = self.selected(settings)?;
        if !NotificationRule::for_repository(settings, repo).enabled {
            return None;
        }
        let name = self.job_workflow.as_ref()?;
        let workflow = self
            .workflows(repo)
            .iter()
            .find(|workflow| normalized(&workflow.name) == *name)?;
        let query = Query::Jobs(repo.clone(), workflow.clone());
        (!self.catalogs.contains_key(&query.key())).then_some(query)
    }

    pub fn can_load(&self, query: &Query, settings: &Settings) -> bool {
        let repo = match query {
            Query::Repositories => return true,
            Query::Repository(repo) => {
                return self.offered_repository(settings).as_ref() == Some(repo);
            }
            Query::Workflows(repo) => repo,
            Query::Jobs(repo, workflow) => {
                if !self.showing_jobs
                    || self.job_workflow.as_deref() != Some(&normalized(&workflow.name))
                {
                    return false;
                }
                repo
            }
        };
        self.selected(settings) == Some(repo)
            && NotificationRule::for_repository(settings, repo).enabled
    }

    pub fn begin(&mut self, query: &Query) -> Option<u64> {
        let key = query.key();
        if matches!(
            self.catalogs.get(&key),
            Some(Load::Queued(_) | Load::Submitted(_))
        ) {
            return None;
        }
        self.sequence += 1;
        self.catalogs.insert(key, Load::Queued(self.sequence));
        Some(self.sequence)
    }

    pub fn is_queued(&self, query: &Query, id: u64) -> bool {
        matches!(self.catalogs.get(&query.key()), Some(Load::Queued(active)) if *active == id)
    }

    pub fn prepare_submission(&mut self, query: &Query, id: u64, ready: bool) -> bool {
        if !self.is_queued(query, id) {
            return false;
        }
        let load = if ready {
            Load::Submitted(id)
        } else {
            Load::WaitingForBackend(query.clone())
        };
        self.catalogs.insert(query.key(), load);
        ready
    }

    pub fn resumable_catalogs(&self, settings: &Settings) -> Vec<Query> {
        self.catalogs
            .values()
            .filter_map(|load| match load {
                Load::WaitingForBackend(query) if self.can_load(query, settings) => {
                    Some(query.clone())
                }
                _ => None,
            })
            .collect()
    }

    fn is_loading(&self, query: &Query, id: u64) -> bool {
        matches!(self.catalogs.get(&query.key()), Some(Load::Queued(active) | Load::Submitted(active)) if *active == id)
    }

    pub fn retire(&mut self, query: &Query, id: u64) {
        if self.is_loading(query, id) {
            self.catalogs.remove(&query.key());
        }
    }

    /// Stores a current result. A successful repository check returns the action that adds it.
    pub fn finish(
        &mut self,
        query: &Query,
        id: u64,
        result: Result<Catalog, String>,
    ) -> Option<Action> {
        if !self.is_loading(query, id) {
            return None;
        }
        let load = match result {
            Ok(Catalog::Repository(repo)) => {
                self.catalogs.remove(&query.key());
                return Some(Action::Add(repo));
            }
            Ok(catalog) => Load::Loaded(catalog),
            Err(message) => Load::Failed(message),
        };
        self.catalogs.insert(query.key(), load);
        None
    }

    /// Call when the user leaves the pane. Repository checks end even after submission.
    pub fn retire_queued_catalogs(&mut self) {
        self.catalogs
            .retain(|key, load| !key.starts_with(CHECK_PREFIX) && !matches!(load, Load::Queued(_)));
    }

    pub fn retain_waiting_catalogs(&mut self) {
        self.catalogs
            .retain(|_, load| matches!(load, Load::WaitingForBackend(_)));
    }

    pub fn fail_waiting_catalogs(&mut self, message: &str) {
        for load in self.catalogs.values_mut() {
            if matches!(load, Load::WaitingForBackend(_)) {
                *load = Load::Failed(message.into());
            }
        }
    }

    pub fn invalidate_catalogs(&mut self) {
        self.catalogs.clear();
    }

    pub fn workflows(&self, repo: &Repository) -> &[Workflow] {
        match self.catalogs.get(&repo.id()) {
            Some(Load::Loaded(Catalog::Workflows(workflows))) => workflows,
            _ => &[],
        }
    }

    pub fn catalog(&self, key: &str) -> Option<&Load> {
        self.catalogs.get(key)
    }

    pub fn confirmation(&self) -> Option<&Repository> {
        self.confirm_removal.as_ref()
    }

    pub fn job_workflow(&self) -> Option<&str> {
        self.job_workflow.as_deref()
    }

    pub fn showing_workflows(&self) -> bool {
        self.showing_workflows
    }

    pub fn showing_jobs(&self) -> bool {
        self.showing_jobs
    }
}

/// Parses `owner/name` and accepts only the characters that GitHub allows.
fn named_repository(text: &str) -> Option<Repository> {
    let valid = |part: &str| {
        part.len() <= 100
            && !matches!(part, "." | "..")
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    Repository::parse(text).filter(|repo| valid(repo.owner()) && valid(repo.name()))
}

pub fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

#[cfg(test)]
mod tests;
