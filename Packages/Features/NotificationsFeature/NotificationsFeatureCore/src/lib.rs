#![forbid(unsafe_code)]

mod schedule;
pub use gh_backend::settings::{Catalog, Query, Workflow};
use gh_settings::{NotificationRule, NotificationTrigger, Repository, Settings, SettingsChange};
pub use schedule::{Configuration, Schedule};
use std::collections::BTreeMap;

pub enum Load {
    Loading(u64),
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
        self.query = value.trim().to_lowercase();
        (!self.query.is_empty() && !self.catalogs.contains_key("")).then_some(Query::Repositories)
    }

    pub fn search_text(&self) -> &str {
        &self.query
    }

    pub fn apply(&mut self, action: Action, settings: &Settings) -> Option<SettingsChange> {
        let selected = match action {
            Action::Select(repo) => repo,
            Action::Add(repo) => {
                self.selection = Some(repo.id());
                self.job_workflow = None;
                let mut repositories = settings.repositories.clone();
                repositories.push(repo);
                return Some(SettingsChange::Repositories(repositories));
            }
            Action::ConfirmRemoval(repo) => {
                self.confirm_removal = Some(repo);
                return None;
            }
            Action::CancelRemoval => {
                self.confirm_removal = None;
                return None;
            }
            Action::Remove(repo) => {
                self.confirm_removal = None;
                let id = repo.id();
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
            Action::Edit(repo, edit) => return edit.change(&repo, settings),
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

    pub fn begin(&mut self, query: &Query) -> Option<u64> {
        let key = query.key();
        if matches!(self.catalogs.get(&key), Some(Load::Loading(_))) {
            return None;
        }
        self.sequence += 1;
        self.catalogs.insert(key, Load::Loading(self.sequence));
        Some(self.sequence)
    }

    pub fn finish(&mut self, query: &Query, id: u64, result: Result<Catalog, String>) {
        let key = query.key();
        if matches!(self.catalogs.get(&key), Some(Load::Loading(active)) if *active == id) {
            self.catalogs.insert(
                key,
                match result {
                    Ok(catalog) => Load::Loaded(catalog),
                    Err(message) => Load::Failed(message),
                },
            );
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

pub fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}
