use super::notification_focus::Controls;
use gh_design_system::{Palette, group, label, setting_row, toggled, typography};
use gh_rust_frontend::settings::{
    NotificationRule, NotificationTrigger, Repository, Settings, SettingsChange,
};
use gpui::{App, Div, MouseButton, Role, div, prelude::*, px};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: i64,
    pub name: String,
    path: String,
    state: String,
    #[serde(rename = "htmlURL")]
    html_url: Option<String>,
    #[serde(rename = "badgeURL")]
    badge_url: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Query {
    Repositories,
    Workflows(Repository),
    Jobs(Repository, Workflow),
}

impl Query {
    pub fn request(&self) -> Value {
        let repository = |repo: &Repository| json!({"owner": repo.owner(), "name": repo.name()});
        let read = match self {
            Self::Repositories => json!({"repositories": {}}),
            Self::Workflows(repo) => json!({"workflows": {"_0": repository(repo)}}),
            Self::Jobs(repo, workflow) => json!({"jobNames": {
                "_0": repository(repo),
                "workflow": {"id": workflow.id, "name": workflow.name, "path": workflow.path,
                    "state": workflow.state, "htmlURL": workflow.html_url, "badgeURL": workflow.badge_url}
            }}),
        };
        json!({"read": {"_0": {"settings": {"_0": read}}}})
    }

    pub fn decode(&self, reply: &Value) -> Option<Catalog> {
        let reply = reply.pointer("/read/_0/settings/_0")?;
        match self {
            Self::Repositories => {
                #[derive(Deserialize)]
                struct Candidate {
                    owner: String,
                    name: String,
                }
                let rows: Vec<Candidate> =
                    serde_json::from_value(reply.pointer("/repositories/_0")?.clone()).ok()?;
                Some(Catalog::Repositories(
                    rows.into_iter()
                        .filter_map(|row| Repository::new(&row.owner, &row.name))
                        .collect(),
                ))
            }
            Self::Workflows(_) => serde_json::from_value(reply.pointer("/workflows/_0")?.clone())
                .ok()
                .map(Catalog::Workflows),
            Self::Jobs(_, _) => serde_json::from_value(reply.pointer("/jobNames/_0")?.clone())
                .ok()
                .map(Catalog::Jobs),
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Repositories => String::new(),
            Self::Workflows(repo) => repo.id(),
            Self::Jobs(repo, workflow) => format!("{}/{}", repo.id(), workflow.id),
        }
    }
}

pub enum Catalog {
    Repositories(Vec<Repository>),
    Workflows(Vec<Workflow>),
    Jobs(Vec<String>),
}

enum Load {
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

    fn selected<'a>(&self, settings: &'a Settings) -> Option<&'a Repository> {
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

    fn workflows(&self, repo: &Repository) -> &[Workflow] {
        match self.catalogs.get(&repo.id()) {
            Some(Load::Loaded(Catalog::Workflows(workflows))) => workflows,
            _ => &[],
        }
    }

    pub(super) fn render(
        &self,
        settings: &Settings,
        permission: &Permission,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let saved_ids: BTreeSet<_> = settings.repositories.iter().map(Repository::id).collect();
        let selection = self.selected(settings).map(Repository::id);
        let mut repositories = group("Repositories", p);
        for repo in &settings.repositories {
            let selected = selection.as_ref() == Some(&repo.id());
            let remove = repo.clone();
            let remove_key = bind(action.clone(), Action::ConfirmRemoval(remove.clone()));
            let remove_menu = bind(action.clone(), Action::RepositoryMenu(remove.clone()));
            let row = toggled(
                controls
                    .button(
                        repo.id(),
                        repo.full_name(),
                        p,
                        bind(action.clone(), Action::Select(repo.clone())),
                    )
                    .flex_1()
                    .justify_start()
                    .when(selected, |row| {
                        row.bg(p.accent.opacity(0.12)).text_color(p.accent)
                    }),
                selected,
                Role::RadioButton,
            )
            .on_key_down(move |event, _, cx| {
                if event.keystroke.key == "backspace" {
                    cx.stop_propagation();
                    cx.defer(remove_key.clone());
                }
            })
            .on_mouse_down(MouseButton::Right, move |_, _, cx| {
                cx.defer(remove_menu.clone())
            });
            repositories = repositories.child(
                gh_design_system::row().child(row).child(
                    controls
                        .button(
                            format!("remove-{}", repo.id()),
                            "Remove",
                            p,
                            bind(action.clone(), Action::ConfirmRemoval(remove)),
                        )
                        .aria_label(format!("Remove {}", repo.full_name())),
                ),
            );
        }
        if settings.repositories.is_empty() {
            repositories = repositories.child(label(
                "Search GitHub to configure a repository.",
                typography::BODY,
                p.secondary,
            ));
        }
        if !self.query.is_empty() {
            let query = Query::Repositories;
            repositories = repositories.children(self.status(&query, controls, p, action.clone()));
            if let Some(Load::Loaded(Catalog::Repositories(rows))) = self.catalogs.get("") {
                let mut seen = saved_ids;
                let matches: Vec<_> = rows
                    .iter()
                    .filter(|repo| {
                        let id = repo.id();
                        id.contains(&self.query) && seen.insert(id)
                    })
                    .collect();
                if matches.is_empty() {
                    repositories = repositories.child(label(
                        "No additional matching repositories.",
                        typography::BODY,
                        p.secondary,
                    ));
                }
                for repo in matches {
                    repositories = repositories.child(
                        setting_row(&repo.full_name(), "", p).child(
                            controls
                                .button(
                                    format!("add-{}", repo.id()),
                                    "Configure",
                                    p,
                                    bind(action.clone(), Action::Add(repo.clone())),
                                )
                                .aria_label(format!("Configure {}", repo.full_name())),
                        ),
                    );
                }
            }
        }
        gh_design_system::column().gap(px(20.))
            .child(permission_group(permission, controls, p, action.clone()))
            .child(repositories)
            .when_some(self.confirm_removal.as_ref(), |page, repo| {
                page.child(setting_row(
                    &format!("Remove {}?", repo.full_name()),
                    "This removes the saved notification rule and stops watching this repository.",
                    p,
                ).child(gh_design_system::row()
                    .child(controls.button("cancel-remove", "Cancel", p, bind(action.clone(), Action::CancelRemoval)))
                    .child(controls.button("confirm-remove", "Remove", p, bind(action.clone(), Action::Remove(repo.clone()))))))
            })
            .when_some(self.selected(settings), |page, repo| {
                page.child(self.rule(repo, &NotificationRule::for_repository(settings, repo), controls, p, action))
            })
    }

    fn rule(
        &self,
        repo: &Repository,
        rule: &NotificationRule,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let edit = move |edit| Action::Edit(repo.clone(), edit);
        let mut rows = group(&repo.full_name(), p).child(
            setting_row(
                "Watch this repository",
                "Evaluate all open pull requests in this repository.",
                p,
            )
            .child(toggle(
                "watch-repo",
                "Watch this repository",
                rule.enabled,
                true,
                Role::Switch,
                controls,
                p,
                bind(action.clone(), edit(Edit::Watch)),
            )),
        );
        for trigger in NotificationTrigger::ALL {
            let title = match trigger {
                NotificationTrigger::PullRequestCreated => "PR created",
                NotificationTrigger::Approval => "PR approved",
                NotificationTrigger::ChangesRequested => "Changes requested",
                NotificationTrigger::NewUnresolvedReviewComment => "New unresolved review comment",
                NotificationTrigger::WorkflowRunCompleted => "Workflow run completed",
                NotificationTrigger::WorkflowJobCompleted => "Workflow job completed",
            };
            rows = rows.child(setting_row(title, "", p).ml(px(14.)).child(toggle(
                trigger.as_str(),
                title,
                rule.triggers.contains(&trigger),
                rule.enabled,
                Role::CheckBox,
                controls,
                p,
                bind(action.clone(), edit(Edit::Trigger(trigger))),
            )));
        }
        rows.child(self.filters(repo, rule, controls, p, action).ml(px(14.)))
    }

    fn filters(
        &self,
        repo: &Repository,
        rule: &NotificationRule,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let workflow_summary = if rule.workflows.is_empty() {
            "All workflows".into()
        } else {
            rule.workflows.join(", ")
        };
        let job_summary = if rule.jobs_by_workflow.is_empty() {
            "All jobs".into()
        } else {
            format!("{} workflow filters", rule.jobs_by_workflow.len())
        };
        let summary = |title: &'static str, subtitle: &str, name, expanded, toggle| {
            setting_row(title, subtitle, p).when(rule.enabled, |row| {
                row.child(
                    controls
                        .button(
                            name,
                            if expanded { "Hide" } else { "Edit" },
                            p,
                            bind(action.clone(), toggle),
                        )
                        .aria_label(format!(
                            "{} {title}",
                            if expanded { "Hide" } else { "Edit" }
                        )),
                )
            })
        };
        let workflows_summary = summary(
            "Workflow filters",
            &workflow_summary,
            "show-workflows",
            self.showing_workflows,
            Action::ToggleWorkflows,
        );
        let jobs_summary = summary(
            "Job filters",
            &job_summary,
            "show-jobs",
            self.showing_jobs,
            Action::ToggleJobs,
        );
        if !rule.enabled || (!self.showing_workflows && !self.showing_jobs) {
            return gh_design_system::column()
                .child(workflows_summary)
                .child(jobs_summary);
        }
        let edit = |edit| bind(action.clone(), Action::Edit(repo.clone(), edit));
        let query = Query::Workflows(repo.clone());
        let mut names: BTreeMap<_, _> = self
            .workflows(repo)
            .iter()
            .map(|workflow| (normalized(&workflow.name), workflow.name.clone()))
            .collect();
        for name in rule.workflows.iter().chain(rule.jobs_by_workflow.keys()) {
            names.entry(name.clone()).or_insert_with(|| name.clone());
        }
        let mut workflow_rows = group("Workflow filters", p)
            .child(
                setting_row(
                    "All workflows",
                    "Empty selection matches every workflow.",
                    p,
                )
                .child(controls.button(
                    "all-workflows",
                    "Clear filters",
                    p,
                    edit(Edit::AllWorkflows),
                )),
            )
            .children(self.status(&query, controls, p, action.clone()));
        let mut job_rows = group("Job filters", p);
        for (key, name) in names {
            workflow_rows = workflow_rows.child(setting_row(&name, "", p).child(toggle(
                format!("workflow-{key}"),
                &format!("Notify for workflow {name}"),
                rule.workflows.contains(&key),
                true,
                Role::CheckBox,
                controls,
                p,
                edit(Edit::Workflow(key.clone())),
            )));
            job_rows = job_rows.child(toggled(
                controls.button(
                    format!("jobs-{key}"),
                    name,
                    p,
                    bind(action.clone(), Action::SelectWorkflow(key.clone())),
                ),
                self.job_workflow.as_ref() == Some(&key),
                Role::RadioButton,
            ));
        }
        if let Some(name) = &self.job_workflow {
            let query = self
                .workflows(repo)
                .iter()
                .find(|workflow| normalized(&workflow.name) == *name)
                .map(|workflow| Query::Jobs(repo.clone(), workflow.clone()));
            let mut jobs = BTreeMap::new();
            if let Some(query) = query {
                if let Some(Load::Loaded(Catalog::Jobs(names))) = self.catalogs.get(&query.key()) {
                    jobs.extend(names.iter().map(|job| (normalized(job), job.clone())));
                }
                job_rows = job_rows.children(self.status(&query, controls, p, action.clone()));
            }
            let saved = rule
                .jobs_by_workflow
                .get(name)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for job in saved {
                jobs.entry(job.clone()).or_insert_with(|| job.clone());
            }
            job_rows = job_rows.child(
                setting_row(
                    "All jobs",
                    "Empty selection matches every job in this workflow.",
                    p,
                )
                .child(controls.button(
                    "clear-jobs",
                    "Clear filters",
                    p,
                    edit(Edit::AllJobs(name.clone())),
                )),
            );
            for (key, job) in jobs {
                job_rows = job_rows.child(setting_row(&job, "", p).child(toggle(
                    format!("job-{key}"),
                    &format!("Notify for {name} job {job}"),
                    saved.contains(&key),
                    true,
                    Role::CheckBox,
                    controls,
                    p,
                    edit(Edit::Job(name.clone(), key)),
                )));
            }
        }
        gh_design_system::column()
            .gap(px(8.))
            .child(workflows_summary)
            .when(self.showing_workflows, |page| page.child(workflow_rows))
            .child(jobs_summary)
            .when(self.showing_jobs, |page| page.child(job_rows))
    }

    fn status(
        &self,
        query: &Query,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Option<Div> {
        let text = match self.catalogs.get(&query.key()) {
            Some(Load::Loading(_)) => {
                return Some(label("Loading…", typography::COMPACT_METADATA, p.secondary));
            }
            Some(Load::Failed(message)) => Some(message.as_str()),
            Some(Load::Loaded(Catalog::Workflows(workflows))) if workflows.is_empty() => {
                Some("No Actions workflows found.")
            }
            Some(Load::Loaded(Catalog::Jobs(jobs))) if jobs.is_empty() => {
                Some("No recent jobs found.")
            }
            _ => None,
        };
        let button = match self.catalogs.get(&query.key()) {
            Some(Load::Failed(_)) => "Retry",
            Some(Load::Loaded(_)) if matches!(query, Query::Jobs(..) | Query::Workflows(..)) => {
                "Refresh"
            }
            None => "Load",
            _ => {
                return text.map(|message| {
                    label(
                        message.to_owned(),
                        typography::COMPACT_METADATA,
                        p.secondary,
                    )
                });
            }
        };
        Some(
            setting_row(text.unwrap_or(""), "", p).child(controls.button(
                format!("load-{}", query.key()),
                button,
                p,
                bind(action, Action::Load(query.clone())),
            )),
        )
    }
}

fn bind(
    action: impl Fn(Action, &mut App) + Clone + 'static,
    value: Action,
) -> impl Fn(&mut App) + Clone + 'static {
    move |cx| action(value.clone(), cx)
}

#[allow(clippy::too_many_arguments)]
fn toggle(
    id: impl Into<gpui::ElementId>,
    title: &str,
    on: bool,
    enabled: bool,
    role: Role,
    controls: &Controls,
    p: Palette,
    action: impl Fn(&mut App) + Clone + 'static,
) -> impl IntoElement {
    let text = if on { "On" } else { "Off" };
    div()
        .when(enabled, |row| {
            row.child(toggled(
                controls
                    .button(id, text, p, action)
                    .aria_label(title.to_owned())
                    .min_w(px(50.)),
                on,
                role,
            ))
        })
        .when(!enabled, |row| {
            row.child(
                label(text, typography::COMPACT_METADATA, p.secondary)
                    .min_w(px(50.))
                    .text_center(),
            )
        })
}

fn normalized(name: &str) -> String {
    name.trim().to_lowercase()
}

fn permission_group(
    permission: &Permission,
    controls: &Controls,
    p: Palette,
    action: impl Fn(Action, &mut App) + Clone + 'static,
) -> Div {
    let (title, subtitle, button) = match permission {
        Permission::Checking => ("Checking permission…", "", None),
        Permission::Needed => (
            "Permission needed",
            "Allow macOS alerts for matching repository events.",
            Some(("Enable", Action::RequestPermission)),
        ),
        Permission::Denied => (
            "Notifications blocked",
            "Allow notifications for GHOrchestrator in System Settings.",
            Some(("Open System Settings", Action::SystemSettings)),
        ),
        Permission::Allowed => ("Notifications allowed", "", None),
        Permission::Quiet => ("Notifications allowed quietly", "", None),
        Permission::Session => ("Notifications allowed for this session", "", None),
        Permission::Unknown => (
            "Permission unknown",
            "Check the notification permission in System Settings.",
            Some(("Open System Settings", Action::SystemSettings)),
        ),
        Permission::Failed(message) => (
            "Could not request permission",
            message.as_str(),
            Some(("Open System Settings", Action::SystemSettings)),
        ),
    };
    group("Permission", p).child(setting_row(title, subtitle, p).when_some(
        button,
        |row, (name, action_value)| {
            row.child(controls.button(
                "notification-permission",
                name,
                p,
                bind(action, action_value),
            ))
        },
    ))
}

#[cfg(feature = "render-fixture")]
pub fn fixture_catalog(query: &Query) -> Catalog {
    match query {
        Query::Repositories => Catalog::Repositories(vec![
            Repository::parse("fixture/project").unwrap(),
            Repository::parse("fixture/tools").unwrap(),
        ]),
        Query::Workflows(_) => Catalog::Workflows(vec![
            Workflow {
                id: 101,
                name: "Build and test".into(),
                path: ".github/workflows/test.yml".into(),
                state: "active".into(),
                html_url: None,
                badge_url: None,
            },
            Workflow {
                id: 102,
                name: "Publish artifacts".into(),
                path: ".github/workflows/publish.yml".into(),
                state: "active".into(),
                html_url: None,
                badge_url: None,
            },
        ]),
        Query::Jobs(_, _) => Catalog::Jobs(vec!["Compile".into(), "Unit tests".into()]),
    }
}
