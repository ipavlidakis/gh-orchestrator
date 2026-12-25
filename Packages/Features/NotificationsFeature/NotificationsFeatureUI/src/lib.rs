#![forbid(unsafe_code)]
#![cfg(target_os = "macos")]

mod focus;
pub use focus::{Controls, NotificationFocus};
use gh_design_system::{Palette, group, label, setting_row, toggled, typography};
use gh_settings::{NotificationRule, NotificationTrigger, Repository, Settings};
use gpui::{App, Div, MouseButton, Role, div, prelude::*, px};
use notifications_feature_core::{
    Action, Catalog, Edit, Load, Pane, Permission, Query, normalized,
};
use std::collections::{BTreeMap, BTreeSet};

pub struct NotificationPane<'a>(pub &'a Pane);

impl NotificationPane<'_> {
    pub fn render(
        self,
        settings: &Settings,
        permission: &Permission,
        controls: &Controls,
        p: Palette,
        action: impl Fn(Action, &mut App) + Clone + 'static,
    ) -> Div {
        let saved_ids: BTreeSet<_> = settings.repositories.iter().map(Repository::id).collect();
        let selection = self.0.selected(settings).map(Repository::id);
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
        if !self.0.search_text().is_empty() {
            let query = Query::Repositories;
            repositories = repositories.children(self.status(&query, controls, p, action.clone()));
            if let Some(Load::Loaded(Catalog::Repositories(rows))) = self.0.catalog("") {
                let mut seen = saved_ids;
                let matches: Vec<_> = rows
                    .iter()
                    .filter(|repo| {
                        let id = repo.id();
                        id.contains(self.0.search_text()) && seen.insert(id)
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
            .when_some(self.0.confirmation(), |page, repo| {
                page.child(setting_row(
                    &format!("Remove {}?", repo.full_name()),
                    "This removes the saved notification rule and stops watching this repository.",
                    p,
                ).child(gh_design_system::row()
                    .child(controls.button("cancel-remove", "Cancel", p, bind(action.clone(), Action::CancelRemoval)))
                    .child(controls.button("confirm-remove", "Remove", p, bind(action.clone(), Action::Remove(repo.clone()))))))
            })
            .when_some(self.0.selected(settings), |page, repo| {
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
            self.0.showing_workflows(),
            Action::ToggleWorkflows,
        );
        let jobs_summary = summary(
            "Job filters",
            &job_summary,
            "show-jobs",
            self.0.showing_jobs(),
            Action::ToggleJobs,
        );
        if !rule.enabled || (!self.0.showing_workflows() && !self.0.showing_jobs()) {
            return gh_design_system::column()
                .child(workflows_summary)
                .child(jobs_summary);
        }
        let edit = |edit| bind(action.clone(), Action::Edit(repo.clone(), edit));
        let query = Query::Workflows(repo.clone());
        let mut names: BTreeMap<_, _> = self
            .0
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
                self.0.job_workflow() == Some(key.as_str()),
                Role::RadioButton,
            ));
        }
        if let Some(name) = self.0.job_workflow() {
            let query = self
                .0
                .workflows(repo)
                .iter()
                .find(|workflow| normalized(&workflow.name) == *name)
                .map(|workflow| Query::Jobs(repo.clone(), workflow.clone()));
            let mut jobs = BTreeMap::new();
            if let Some(query) = query {
                if let Some(Load::Loaded(Catalog::Jobs(names))) = self.0.catalog(&query.key()) {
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
                    edit(Edit::AllJobs(name.to_owned())),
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
                    edit(Edit::Job(name.to_owned(), key)),
                )));
            }
        }
        gh_design_system::column()
            .gap(px(8.))
            .child(workflows_summary)
            .when(self.0.showing_workflows(), |page| page.child(workflow_rows))
            .child(jobs_summary)
            .when(self.0.showing_jobs(), |page| page.child(job_rows))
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
        let button = match self.0.catalog(&query.key()) {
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
