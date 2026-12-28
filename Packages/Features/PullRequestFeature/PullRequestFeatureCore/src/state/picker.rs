//! Opens, fills and sends the sidebar picker.
use super::*;
use crate::picker::{Choice, Mark, Picker, Source};
use crate::review::{Action, Attempt, Edit, Field};
use metadata::{Label, MetadataChange, Milestone, Person, Project, ProjectItem, Team};

impl State {
    /// Opens the picker. A selection that GitHub refused is still there.
    pub fn open_picker(&mut self, field: Field, item: Option<&str>) -> bool {
        if !self.can_edit(field) || self.writes.phase().is_some() {
            return false;
        }
        if field == Field::Status
            && !item
                .and_then(|id| self.project_item(id))
                .is_some_and(ProjectItem::can_set_status)
        {
            return false;
        }
        let (kept, saved) = self.saved_choices(field, item);
        let retained = self
            .picker
            .take()
            .filter(|picker| picker.field == field && picker.item.as_deref() == item);
        let picker = match retained {
            Some(mut picker) => {
                picker.rebase(kept, saved);
                picker
            }
            None => Picker::new(field, item.map(str::to_owned), kept, saved),
        };
        self.show_picker(picker);
        self.request_choices(true);
        true
    }

    fn saved_choices(&self, field: Field, item: Option<&str>) -> (Vec<Choice>, Vec<String>) {
        let summary = self.summary.as_ref();
        let kept: Vec<Choice> = match field {
            Field::Title => Vec::new(),
            Field::Reviewers => self
                .current_requests()
                .into_iter()
                .flat_map(|page| &page.nodes)
                .filter_map(|request| {
                    let mut choice = request_choice(request)?;
                    // Without team access the runtime can only add a request.
                    choice.locked = !self.reads_teams();
                    Some(choice)
                })
                .collect(),
            Field::Assignees => {
                let page = summary.and_then(|summary| summary.assignees.as_ref());
                page.into_iter()
                    .flat_map(|page| page.nodes.iter().cloned().map(person))
                    .collect()
            }
            Field::Labels => {
                let page = summary.and_then(|summary| summary.labels.as_ref());
                page.into_iter()
                    .flat_map(|page| page.nodes.iter().cloned().map(label))
                    .collect()
            }
            Field::Milestone => {
                let current = summary.and_then(|summary| summary.milestone.clone());
                current.map(milestone).into_iter().collect()
            }
            Field::Projects => {
                let items = self.project_items.iter().flat_map(|page| &page.nodes);
                items.map(|item| project(item.project.clone())).collect()
            }
            Field::Status => {
                let Some(item) = item.and_then(|id| self.project_item(id)) else {
                    return Default::default();
                };
                let options = item.project.status.iter().flat_map(|field| &field.options);
                let choices = options.map(|option| Choice {
                    id: option.id.clone(),
                    title: option.name.clone(),
                    detail: filled(Some(option.description.clone())),
                    mark: Mark::Color(status_color(&option.color)),
                    locked: false,
                });
                let saved = item.status_option().map(str::to_owned);
                return (choices.collect(), saved.into_iter().collect());
            }
        };
        let saved = kept.iter().map(|choice| choice.id.clone()).collect();
        (kept, saved)
    }

    /// The reads behind the open picker.
    pub fn choice_reads(&self) -> Vec<Resource> {
        let Some(picker) = &self.picker else {
            return Vec::new();
        };
        self.sources(picker.field)
            .into_iter()
            .map(|source| Resource::Choices(source, picker.query().to_owned()))
            .collect()
    }

    fn request_choices(&mut self, first: bool) {
        for resource in self.choice_reads() {
            let Resource::Choices(source, _) = &resource else {
                continue;
            };
            let Some(picker) = self.picker.as_ref().filter(|picker| {
                // A complete list needs no other page.
                first || !picker.is_loaded(*source)
            }) else {
                continue;
            };
            let next = picker.next(*source);
            self.queue(resource, next);
        }
    }

    pub fn search_picker(&mut self, query: String) {
        if self
            .picker
            .as_mut()
            .is_some_and(|picker| picker.search(query))
        {
            self.request_choices(true);
        }
    }

    /// Loads the next page, or tries a failed search or team read again.
    pub fn load_choices(&mut self) {
        if self.needs_team_access() {
            self.restart(Resource::ReviewRequests);
        }
        self.request_choices(false);
    }

    pub(super) fn accept_choices(
        &mut self,
        source: Source,
        query: &str,
        first: bool,
        value: Value,
    ) -> Result<(), &'static str> {
        let (mut choices, info) = match source {
            Source::Users => page(value, person)?,
            Source::Teams => page(value, team)?,
            Source::Labels => page(value, label)?,
            Source::Milestones => page(value, milestone)?,
            Source::RepositoryProjects | Source::OwnerProjects => page(value, project)?,
        };
        let author = self
            .summary
            .as_ref()
            .and_then(|summary| Some(summary.author.as_ref()?.login.clone()));
        let Some(picker) = self
            .picker
            .as_mut()
            .filter(|picker| picker.query() == query)
        else {
            return Ok(());
        };
        if picker.field == Field::Reviewers && source == Source::Users {
            // GitHub does not let an author review their own pull request.
            choices.retain(|choice| Some(&choice.title) != author.as_ref());
        }
        if picker.add(source, choices, first, info, PAGE_LIMIT) {
            Ok(())
        } else {
            Err("GitHub returned an invalid continuation.")
        }
    }

    /// Whether the selected review requests need team access that this window lost.
    /// Without it the runtime can only add people.
    pub fn needs_team_access(&self) -> bool {
        self.picker.as_ref().is_some_and(|picker| {
            let changes = picker.difference();
            picker.field == Field::Reviewers
                && !self.reads_teams()
                && (!changes.removed.is_empty()
                    || changes.added.iter().any(|id| picker.is_team(id)))
        })
    }

    /// Sends the selected changes once. Each project is a separate write.
    pub fn submit_picker(&mut self) -> Option<Attempt> {
        let picker = self.picker.as_ref()?;
        let difference = picker.difference();
        if difference == Default::default() {
            return None;
        }
        let (ids, expected) = (picker.selected(), picker.saved());
        let change = match picker.field {
            Field::Title => return None,
            // The picker stays open. It shows why GitHub did not get the change.
            Field::Reviewers if self.needs_team_access() => return None,
            Field::Reviewers if !self.reads_teams() => {
                return self.send(Edit::RequestReviewers(difference.added));
            }
            Field::Reviewers => {
                let (add_teams, add_users) = difference
                    .added
                    .into_iter()
                    .partition(|id| picker.is_team(id));
                MetadataChange::Reviewers {
                    add_users,
                    add_teams,
                    remove: difference.removed,
                }
            }
            Field::Assignees => MetadataChange::Assignees { ids, expected },
            Field::Labels => MetadataChange::Labels { ids, expected },
            Field::Milestone => MetadataChange::Milestone {
                id: ids.into_iter().next(),
                expected: expected.into_iter().next(),
            },
            Field::Projects => match difference.removed.into_iter().next() {
                Some(project) => {
                    let items = &self.project_items.as_ref()?.nodes;
                    let item = items.iter().find(|item| item.project.id == project)?;
                    MetadataChange::RemoveFromProject {
                        item: item.id.clone(),
                        project,
                    }
                }
                None => MetadataChange::AddToProject {
                    project: difference.added.into_iter().next()?,
                },
            },
            Field::Status => {
                let item = self.project_item(picker.item.as_ref()?)?;
                MetadataChange::ProjectStatus {
                    project: item.project.id.clone(),
                    item: item.id.clone(),
                    option: ids.into_iter().next(),
                    expected: expected.into_iter().next(),
                }
            }
        };
        self.send(Edit::Sidebar(change))
    }

    fn send(&mut self, edit: Edit) -> Option<Attempt> {
        let attempt = self.begin_edit(edit)?;
        if let Some(picker) = &mut self.picker {
            picker.open = false;
        }
        Some(attempt)
    }

    /// Sends the next project after GitHub confirmed `previous`. A refused one stays unsent.
    pub fn continue_picker(&mut self, previous: &Attempt) -> Option<Attempt> {
        let Action::Metadata(edit) = &previous.action else {
            return None;
        };
        let waits = self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.field == Field::Projects && !picker.open);
        let waits = waits && !self.writes.failed;
        if edit.field() == Field::Projects && waits {
            self.submit_picker()
        } else {
            None
        }
    }
}

fn page<T: serde::de::DeserializeOwned>(
    value: Value,
    choice: impl Fn(T) -> Choice,
) -> Result<(Vec<Choice>, PageInfo), &'static str> {
    let page: Page<T> = reads::decode(value)?;
    Ok((page.nodes.into_iter().map(choice).collect(), page.page_info))
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

fn person(person: Person) -> Choice {
    Choice {
        id: person.id,
        title: person.login,
        detail: filled(person.name),
        mark: Mark::Person(person.avatar_url),
        locked: false,
    }
}

fn team(team: Team) -> Choice {
    Choice {
        id: team.id,
        title: team.name,
        detail: Some("Team".into()),
        mark: Mark::Team(team.avatar_url),
        locked: false,
    }
}

fn request_choice(request: &ReviewRequest) -> Option<Choice> {
    let reviewer = request.requested_reviewer.clone()?;
    let is_team = reviewer.kind.as_deref() == Some("Team");
    Some(Choice {
        id: reviewer.id?,
        title: if is_team {
            reviewer.name.clone()?
        } else {
            reviewer.login?
        },
        detail: if is_team {
            Some("Team".into())
        } else {
            filled(reviewer.name)
        },
        mark: if is_team {
            Mark::Team(reviewer.avatar_url)
        } else {
            Mark::Person(reviewer.avatar_url)
        },
        locked: false,
    })
}

fn label(label: Label) -> Choice {
    Choice {
        mark: label.rgb().map_or(Mark::None, Mark::Color),
        id: label.id,
        title: label.name,
        detail: filled(label.description),
        locked: false,
    }
}

fn milestone(milestone: Milestone) -> Choice {
    Choice {
        id: milestone.id,
        title: milestone.title,
        detail: Some(format!("{:.0}% complete", milestone.progress_percentage)),
        mark: Mark::None,
        locked: false,
    }
}

fn project(project: Project) -> Choice {
    Choice {
        id: project.id,
        title: project.title,
        detail: None,
        mark: Mark::None,
        locked: !project.viewer_can_update,
    }
}

/// GitHub's colour for a single-select option.
pub fn status_color(name: &str) -> u32 {
    match name {
        "BLUE" => 0x0969da,
        "GREEN" => 0x1a7f37,
        "YELLOW" => 0x9a6700,
        "ORANGE" => 0xbc4c00,
        "RED" => 0xcf222e,
        "PINK" => 0xbf3989,
        "PURPLE" => 0x8250df,
        _ => 0x59636e,
    }
}
