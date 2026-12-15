//! Baselines and events for complete typed repository notification signals.

pub mod reader;
pub mod replay;

use crate::dashboard::Review;
use crate::reads::SessionIdentity;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Each trigger advances its own repository baseline. Declaration order is event order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Trigger {
    PullRequestCreated,
    Approval,
    ChangesRequested,
    NewUnresolvedReviewComment,
    WorkflowRunCompleted,
    WorkflowJobCompleted,
}

/// An enabled repository subscription. Disabled repositories can be omitted.
#[derive(Default)]
pub struct Subscription {
    /// The observed repository's owner/name.
    pub repository: String,
    pub triggers: BTreeSet<Trigger>,
    pub workflow_names: BTreeSet<String>,
    pub job_names_by_workflow: BTreeMap<String, BTreeSet<String>>,
}

/// A normalized repository identity and its independently comparable signal.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Scope {
    repository: String,
    trigger: Trigger,
}

impl Scope {
    pub fn new(repository: &str, trigger: Trigger) -> Self {
        Self {
            repository: normalized_name(repository),
            trigger,
        }
    }
}

/// Effective settings for notification evaluation. Present canonically normalized Unicode names
/// at the typed boundary. Matching here trims and lowercases names and ignores filter order.
#[derive(Default)]
pub struct Subscriptions(BTreeMap<String, BTreeMap<Trigger, Filters>>);

impl Subscriptions {
    /// Builds independently comparable settings for each enabled trigger.
    /// Uses the first subscription for each repository, matching the Swift settings lookup.
    pub fn new(subscriptions: impl IntoIterator<Item = Subscription>) -> Self {
        let mut repositories = BTreeMap::new();
        for subscription in subscriptions {
            repositories
                .entry(normalized_name(&subscription.repository))
                .or_insert_with(|| {
                    let actions = Filters::new(
                        subscription.workflow_names,
                        subscription.job_names_by_workflow,
                    );
                    subscription
                        .triggers
                        .into_iter()
                        .map(|trigger| {
                            let filters = match trigger {
                                Trigger::WorkflowRunCompleted => Filters {
                                    workflows: actions.workflows.clone(),
                                    ..Filters::default()
                                },
                                Trigger::WorkflowJobCompleted => actions.clone(),
                                _ => Filters::default(),
                            };
                            (trigger, filters)
                        })
                        .collect()
                });
        }
        Self(repositories)
    }

    /// Finds removed signals and changed filters. Accumulate these across settings changes
    /// so a scope removed and restored before a poll still seeds quietly.
    pub fn retired_scopes(&self, next: &Self) -> BTreeSet<Scope> {
        let mut retired = BTreeSet::new();
        for (repository, signals) in &self.0 {
            let current = next.0.get(repository);
            for (&trigger, filters) in signals {
                if current.and_then(|current| current.get(&trigger)) != Some(filters) {
                    retired.insert(Scope::new(repository, trigger));
                }
            }
        }
        retired
    }
}

/// A repository poll with at most one row per open PR. Only complete triggers replace their
/// baselines. Omit unrequested, partial or denied triggers from `complete_triggers`.
pub struct Snapshot {
    pub repository: String,
    pub pull_requests: Vec<PullRequest>,
    pub complete_triggers: BTreeSet<Trigger>,
}

/// The typed notification fields for one open pull request.
#[derive(Default)]
pub struct PullRequest {
    pub number: i64,
    pub title: String,
    pub url: String,
    pub author_login: Option<String>,
    pub review: Review,
    pub comments: Vec<Comment>,
    pub workflows: Vec<Workflow>,
}

/// One unresolved review comment. Its target URL is the stable baseline identity.
pub struct Comment {
    pub url: String,
    pub author_login: String,
    pub body: String,
    pub file: String,
}

/// One Actions workflow result for the reported attempt.
#[derive(Clone)]
pub struct Workflow {
    pub id: i64,
    /// Use zero when the snapshot has no attempt number.
    pub attempt: i64,
    pub name: String,
    /// The decoded Actions status equals `completed`, ignoring ASCII case.
    pub completed: bool,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
    pub jobs: Vec<Job>,
}

/// One job in the supplied workflow attempt.
#[derive(Clone)]
pub struct Job {
    pub id: i64,
    pub name: String,
    pub completed: bool,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
}

/// The emitted workflow identity and result shared by run and job events.
#[derive(Debug, Eq, PartialEq)]
pub struct WorkflowEvent {
    pub id: i64,
    pub attempt: i64,
    pub name: String,
    pub conclusion: Option<String>,
}

/// Event-specific metadata for the app's notification presentation.
#[derive(Debug, Eq, PartialEq)]
pub enum EventKind {
    PullRequestCreated,
    Approval,
    ChangesRequested,
    NewUnresolvedReviewComment {
        author_login: String,
        body: String,
        file: String,
    },
    WorkflowRunCompleted(WorkflowEvent),
    WorkflowJobCompleted {
        workflow: WorkflowEvent,
        id: i64,
        name: String,
        conclusion: Option<String>,
    },
}

/// An evaluated event with display values and the Swift-equivalent navigation target.
#[derive(Debug, Eq, PartialEq)]
pub struct Event {
    pub repository: String,
    pub pull_request_number: i64,
    pub pull_request_title: String,
    pub pull_request_url: String,
    pub target_url: String,
    pub author_login: Option<String>,
    pub kind: EventKind,
}

impl Event {
    /// The same semantic event identifier as the Swift evaluator's event model.
    pub fn id(&self) -> String {
        let repository = normalized_name(&self.repository);
        let number = self.pull_request_number;
        match &self.kind {
            EventKind::PullRequestCreated => format!("{repository}#{number}:created"),
            EventKind::Approval => format!("{repository}#{number}:approval"),
            EventKind::ChangesRequested => format!("{repository}#{number}:changes-requested"),
            EventKind::NewUnresolvedReviewComment { .. } => {
                format!("{repository}#{number}:comment:{}", self.target_url)
            }
            EventKind::WorkflowRunCompleted(run) => format!(
                "{repository}#{number}:workflow:{}:attempt:{}:completed:{}",
                run.id,
                run.attempt,
                run.conclusion.as_deref().unwrap_or("none"),
            ),
            EventKind::WorkflowJobCompleted {
                workflow,
                id,
                conclusion,
                ..
            } => format!(
                "{repository}#{number}:workflow:{}:attempt:{}:job:{id}:completed:{}",
                workflow.id,
                workflow.attempt,
                conclusion.as_deref().unwrap_or("none"),
            ),
        }
    }
}

/// The logical notification generation. Epochs increase across settings and accounts within
/// an incarnation. An equivalent credential reconnect keeps the generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Generation {
    pub account: SessionIdentity,
    pub epoch: u64,
}

/// The last complete poll data for each enabled repository and trigger.
/// The runtime also checks the scheduler's operation ticket before applying a poll result.
#[derive(Default)]
pub struct Baseline {
    configuration: Option<(Generation, Subscriptions)>,
    latest_epoch: Option<u64>,
    repositories: HashMap<String, BTreeMap<Trigger, Signal>>,
}

impl Baseline {
    /// Applies a newer settings generation. `retired` includes changes coalesced before this
    /// configuration arrived. A different account starts with an empty baseline.
    pub fn configure(
        &mut self,
        generation: Generation,
        subscriptions: Subscriptions,
        retired: &BTreeSet<Scope>,
    ) -> bool {
        if self
            .latest_epoch
            .is_some_and(|epoch| epoch >= generation.epoch)
        {
            return false;
        }
        if let Some((previous, settings)) = &self.configuration {
            if previous.account == generation.account {
                let removed = settings.retired_scopes(&subscriptions);
                for scope in retired.iter().chain(&removed) {
                    if let Some(signals) = self.repositories.get_mut(&scope.repository) {
                        signals.remove(&scope.trigger);
                    }
                }
                self.repositories.retain(|_, signals| !signals.is_empty());
            } else {
                self.repositories.clear();
            }
        }
        self.configuration = Some((generation, subscriptions));
        self.latest_epoch = Some(generation.epoch);
        true
    }

    /// Checks the logical generation of a poll or produced batch. The runtime also checks
    /// its physical lease when publishing or delivering an event.
    pub fn is_current(&self, generation: Generation) -> bool {
        self.configuration
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
    }

    /// Clears the matching account without allowing retired settings to be replayed.
    pub fn retire(&mut self, account: SessionIdentity) {
        if self
            .configuration
            .as_ref()
            .is_some_and(|(current, _)| current.account == account)
        {
            self.configuration = None;
            self.repositories.clear();
        }
    }

    /// Advances only current, complete scopes. `None` means the generation is stale.
    /// The first complete result for each scope seeds a baseline quietly.
    pub fn evaluate(
        &mut self,
        generation: Generation,
        snapshots: &[Snapshot],
    ) -> Option<Vec<Event>> {
        if !self.is_current(generation) {
            return None;
        }
        let (_, subscriptions) = self.configuration.as_ref()?;
        let mut events = Vec::new();
        for snapshot in snapshots {
            let key = normalized_name(&snapshot.repository);
            let Some(settings) = subscriptions.0.get(&key) else {
                continue;
            };
            let signals = self.repositories.entry(key).or_default();
            Self::evaluate_repository(snapshot, settings, signals, &mut events);
        }
        Some(events)
    }

    fn evaluate_repository(
        snapshot: &Snapshot,
        settings: &BTreeMap<Trigger, Filters>,
        signals: &mut BTreeMap<Trigger, Signal>,
        events: &mut Vec<Event>,
    ) {
        let previous_creation = signals.get(&Trigger::PullRequestCreated).filter(|_| {
            snapshot
                .complete_triggers
                .contains(&Trigger::PullRequestCreated)
        });
        let mut rows: Vec<_> = snapshot
            .pull_requests
            .iter()
            .map(|pull_request| {
                let created = previous_creation
                    .is_some_and(|signal| !signal.contains_key(&pull_request.number));
                (pull_request, created, Vec::new())
            })
            .collect();
        for (&trigger, filters) in settings {
            if !snapshot.complete_triggers.contains(&trigger) {
                continue;
            }
            let previous = signals.remove(&trigger);
            let seeded = previous.is_some();
            let mut previous = previous.unwrap_or_default();
            let mut next = Signal::with_capacity(rows.len());
            for (pull_request, created, row_events) in &mut rows {
                let previous = previous.remove(&pull_request.number);
                let is_new = previous.is_none();
                let comparable =
                    seeded && (trigger == Trigger::PullRequestCreated || (!is_new && !*created));
                let mut state = previous.unwrap_or_default();
                let context = EventContext {
                    repository: &snapshot.repository,
                    pull_request,
                };
                state.advance(
                    trigger,
                    filters,
                    &context,
                    is_new,
                    comparable.then_some(row_events),
                );
                next.insert(pull_request.number, state);
            }
            signals.insert(trigger, next);
        }
        events.extend(rows.into_iter().flat_map(|(_, _, row_events)| row_events));
    }
}

#[derive(Clone, Default, Eq, PartialEq)]
struct Filters {
    workflows: BTreeSet<String>,
    jobs: BTreeMap<String, BTreeSet<String>>,
}

impl Filters {
    fn new(workflows: BTreeSet<String>, jobs: BTreeMap<String, BTreeSet<String>>) -> Self {
        Self {
            workflows: normalized_names(workflows),
            jobs: jobs
                .into_iter()
                .filter_map(|(workflow, names)| {
                    let workflow = normalized_name(&workflow);
                    let names = normalized_names(names);
                    (!workflow.is_empty() && !names.is_empty()).then_some((workflow, names))
                })
                .collect(),
        }
    }

    fn matches_workflow(&self, name: &str) -> bool {
        !name.is_empty() && (self.workflows.is_empty() || self.workflows.contains(name))
    }

    fn matches_job(&self, workflow: &str, name: &str) -> bool {
        let name = normalized_name(name);
        !name.is_empty()
            && self
                .jobs
                .get(workflow)
                .is_none_or(|names| names.contains(&name))
    }
}

type Signal = HashMap<i64, PullState>;

#[derive(Default)]
struct PullState {
    review: Review,
    comments: HashSet<String>,
    runs: HashMap<i64, AttemptState>,
}

impl PullState {
    fn advance(
        &mut self,
        trigger: Trigger,
        filters: &Filters,
        context: &EventContext<'_>,
        is_new: bool,
        events: Option<&mut Vec<Event>>,
    ) {
        match trigger {
            Trigger::PullRequestCreated => {
                if is_new && let Some(events) = events {
                    events.push(context.make(EventKind::PullRequestCreated, None));
                }
            }
            Trigger::Approval | Trigger::ChangesRequested => {
                let (target, kind) = if trigger == Trigger::Approval {
                    (Review::Approved, EventKind::Approval)
                } else {
                    (Review::ChangesRequested, EventKind::ChangesRequested)
                };
                let review = context.pull_request.review;
                if self.review != target
                    && review == target
                    && let Some(events) = events
                {
                    events.push(context.make(kind, None));
                }
                self.review = review;
            }
            Trigger::NewUnresolvedReviewComment => {
                let mut events = events;
                for comment in &context.pull_request.comments {
                    if self.comments.insert(comment.url.clone())
                        && let Some(events) = events.as_deref_mut()
                    {
                        events.push(context.make(
                            EventKind::NewUnresolvedReviewComment {
                                author_login: comment.author_login.clone(),
                                body: comment.body.clone(),
                                file: comment.file.clone(),
                            },
                            Some(&comment.url),
                        ));
                    }
                }
            }
            Trigger::WorkflowRunCompleted | Trigger::WorkflowJobCompleted => {
                self.advance_workflows(trigger, filters, context, events);
            }
        }
    }

    fn advance_workflows(
        &mut self,
        trigger: Trigger,
        filters: &Filters,
        context: &EventContext<'_>,
        mut events: Option<&mut Vec<Event>>,
    ) {
        for run in &context.pull_request.workflows {
            let name = normalized_name(&run.name);
            if !filters.matches_workflow(&name) {
                continue;
            }
            let state = self.runs.entry(run.id).or_default();
            if run.attempt < state.attempt {
                continue;
            }
            if run.attempt > state.attempt {
                *state = AttemptState {
                    attempt: run.attempt,
                    ..AttemptState::default()
                };
            }
            if trigger == Trigger::WorkflowRunCompleted {
                if run.completed && !state.completed {
                    state.completed = true;
                    if let Some(events) = events.as_deref_mut() {
                        events.push(context.make(
                            EventKind::WorkflowRunCompleted(run.event()),
                            run.details_url.as_deref(),
                        ));
                    }
                }
            } else {
                for job in &run.jobs {
                    if job.completed
                        && filters.matches_job(&name, &job.name)
                        && state.jobs.insert(job.id)
                        && let Some(events) = events.as_deref_mut()
                    {
                        events.push(context.make(
                            EventKind::WorkflowJobCompleted {
                                workflow: run.event(),
                                id: job.id,
                                name: job.name.clone(),
                                conclusion: job.conclusion.clone(),
                            },
                            job.details_url.as_deref().or(run.details_url.as_deref()),
                        ));
                    }
                }
            }
        }
    }
}

#[derive(Default)]
struct AttemptState {
    attempt: i64,
    completed: bool,
    jobs: HashSet<i64>,
}

impl Workflow {
    fn event(&self) -> WorkflowEvent {
        WorkflowEvent {
            id: self.id,
            attempt: self.attempt,
            name: self.name.clone(),
            conclusion: self.conclusion.clone(),
        }
    }
}

struct EventContext<'a> {
    repository: &'a str,
    pull_request: &'a PullRequest,
}

impl EventContext<'_> {
    fn make(&self, kind: EventKind, target: Option<&str>) -> Event {
        Event {
            repository: self.repository.to_owned(),
            pull_request_number: self.pull_request.number,
            pull_request_title: self.pull_request.title.clone(),
            pull_request_url: self.pull_request.url.clone(),
            target_url: target.unwrap_or(&self.pull_request.url).to_owned(),
            author_login: self.pull_request.author_login.clone(),
            kind,
        }
    }
}

fn normalized_name(name: &str) -> String {
    name.trim().to_lowercase()
}

fn normalized_names(names: BTreeSet<String>) -> BTreeSet<String> {
    names
        .into_iter()
        .map(|name| normalized_name(&name))
        .filter(|name| !name.is_empty())
        .collect()
}
