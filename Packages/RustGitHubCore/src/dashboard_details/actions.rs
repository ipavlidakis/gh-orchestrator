use super::{DetailFields, ExternalCheck, Route};
use crate::dashboard::DashboardAddress;
use crate::json;
use crate::reads::ReadError;
use std::collections::{BTreeMap, HashSet};
use std::time::SystemTime;

const MAX_CONCURRENT_RUNS: usize = 8;
const DEFAULT_PAGE_SIZE: usize = 30;

/// URL components used for Actions link admission. Resolve these with the
/// same URL rules as other decoded fields. `path` is the platform's URL path,
/// and `encoded_path` is the URL components' original encoded path.
pub struct DetailUrlParts {
    pub scheme: Option<String>,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub has_user_info: bool,
    pub path: String,
    pub encoded_path: String,
}

/// A job opened from an Actions check without an associated workflow result.
#[derive(Debug, Eq, PartialEq)]
pub struct ActionsJobTarget {
    pub job_id: i64,
    pub run_id: Option<i64>,
}

/// Expanded dashboard checks, in the order of the reported check contexts.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct CheckDetails {
    pub is_complete: bool,
    pub workflow_runs: Vec<WorkflowRun>,
    pub external_checks: Vec<ExternalCheck>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkflowRun {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
    pub jobs: Vec<WorkflowJob>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkflowJob {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub details_url: Option<String>,
    pub created_at: Option<SystemTime>,
    pub started_at: Option<SystemTime>,
    pub completed_at: Option<SystemTime>,
    pub steps: Vec<WorkflowStep>,
}

#[derive(Debug, Eq, PartialEq)]
pub struct WorkflowStep {
    pub number: i64,
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<SystemTime>,
    pub completed_at: Option<SystemTime>,
    pub details_url: Option<String>,
}

/// Failure to complete the selected workflow's job list.
#[derive(Debug, Eq, PartialEq)]
pub enum WorkflowJobsError {
    Read(ReadError),
    Json(json::Error),
    InvalidResponse(&'static str),
    Incomplete,
    PageLimit,
}

pub(super) struct CheckContext {
    pub check: ExternalCheck,
    pub actions: bool,
    pub workflow: Option<WorkflowReference>,
}

pub(super) struct WorkflowReference {
    pub id: i64,
    pub name: Option<String>,
    pub url: Option<String>,
}

pub(super) struct WorkflowMetadata {
    pub name: Option<String>,
    pub status: Option<String>,
    pub conclusion: Option<String>,
    pub url: Option<String>,
}

#[derive(Default)]
pub(super) struct CheckContexts {
    pub is_complete: bool,
    pub runs: Vec<CheckContext>,
    pub statuses: Vec<ExternalCheck>,
}

impl CheckContexts {
    /// Resolve REST workflow IDs before deciding to send the metadata request.
    /// Missing or unsupported Actions links cause the caller to use GraphQL.
    pub fn resolve_rest_workflows(
        &mut self,
        address: &DashboardAddress,
        fields: &impl DetailFields,
    ) -> Result<bool, ()> {
        let mut has_workflows = false;
        for context in self.runs.iter_mut().filter(|context| context.actions) {
            let url = context.check.details_url.as_deref().ok_or(())?;
            let parts = fields.url_parts(url).ok_or(())?;
            let mut path = parts.path.split('/').filter(|part| !part.is_empty());
            let owner = path.next().ok_or(())?;
            let repo = path.next().ok_or(())?;
            if !matches_repository(address, owner, repo)
                || path.next() != Some("actions")
                || path.next() != Some("runs")
            {
                return Err(());
            }
            // Swift's REST workflow lookup accepts an Int in this path.
            let id = path
                .next()
                .and_then(|part| part.parse::<i64>().ok())
                .filter(|id| *id > 0)
                .ok_or(())?;
            context.workflow = Some(WorkflowReference {
                id,
                name: None,
                url: None,
            });
            has_workflows = true;
        }
        Ok(has_workflows)
    }

    pub fn admits_metadata(&self, metadata: &BTreeMap<i64, WorkflowMetadata>) -> bool {
        self.runs
            .iter()
            .filter_map(|run| run.workflow.as_ref())
            .all(|workflow| {
                metadata
                    .get(&workflow.id)
                    .is_some_and(|run| run.status.is_some())
            })
    }
}

pub(super) struct JobPage {
    pub total_count: Option<i64>,
    pub jobs: Vec<WorkflowJob>,
}

pub(super) struct JobEnrichment {
    is_complete: bool,
    runs: Vec<RunJobs>,
    external_checks: Vec<ExternalCheck>,
    next_run: usize,
    remaining: usize,
    maximum_pages: usize,
}

impl JobEnrichment {
    pub fn new(
        contexts: CheckContexts,
        mut metadata: BTreeMap<i64, WorkflowMetadata>,
        address: &DashboardAddress,
        fields: &impl DetailFields,
        maximum_pages: usize,
    ) -> Self {
        let mut seen = HashSet::new();
        let mut runs = Vec::new();
        let mut external_checks = Vec::new();
        for CheckContext {
            mut check,
            actions,
            workflow,
        } in contexts.runs
        {
            if let Some(workflow) = workflow {
                if seen.insert(workflow.id) {
                    let metadata = metadata.remove(&workflow.id);
                    runs.push(RunJobs::new(workflow, check, metadata));
                }
            } else {
                if actions {
                    check.actions_target = check
                        .details_url
                        .as_deref()
                        .and_then(|url| fields.url_parts(url))
                        .and_then(|parts| external_job_target(address, &parts));
                }
                external_checks.push(check);
            }
        }
        external_checks.extend(contexts.statuses);
        Self {
            is_complete: contexts.is_complete,
            remaining: runs.len(),
            runs,
            external_checks,
            next_run: 0,
            maximum_pages: maximum_pages.max(1),
        }
    }

    pub fn start(&mut self) -> Vec<Route> {
        (0..MAX_CONCURRENT_RUNS)
            .filter_map(|_| self.start_next())
            .collect()
    }

    pub fn accept_page(
        &mut self,
        slot: usize,
        page: usize,
        response: JobPage,
    ) -> Result<Option<Route>, WorkflowJobsError> {
        let run = &mut self.runs[slot];
        let count = response.jobs.len();
        let prior = run.jobs.len();
        run.jobs.extend(
            response
                .jobs
                .into_iter()
                .filter(|job| run.seen.insert(job.id)),
        );
        // Ordinary workflow job pages use the cumulative unique count.
        // When GitHub omits total_count, a full default page implies more.
        let has_more = match response.total_count {
            Some(total) => (run.jobs.len() as i128) < i128::from(total),
            None => count == DEFAULT_PAGE_SIZE,
        };
        if !has_more {
            self.remaining -= 1;
            return Ok(self.start_next());
        }
        if prior == run.jobs.len() {
            return Err(WorkflowJobsError::Incomplete);
        }
        if page >= self.maximum_pages {
            return Err(WorkflowJobsError::PageLimit);
        }
        Ok(Some(Route::Jobs {
            slot,
            run_id: run.reference.id,
            page: page + 1,
        }))
    }

    pub fn is_finished(&self) -> bool {
        self.remaining == 0
    }

    pub fn finish(&mut self) -> CheckDetails {
        CheckDetails {
            is_complete: self.is_complete,
            workflow_runs: self.runs.drain(..).map(RunJobs::finish).collect(),
            external_checks: std::mem::take(&mut self.external_checks),
        }
    }

    fn start_next(&mut self) -> Option<Route> {
        let slot = self.next_run;
        let run = self.runs.get(slot)?;
        self.next_run += 1;
        Some(Route::Jobs {
            slot,
            run_id: run.reference.id,
            page: 1,
        })
    }
}

struct RunJobs {
    reference: WorkflowReference,
    first_check: ExternalCheck,
    metadata: Option<WorkflowMetadata>,
    seen: HashSet<i64>,
    jobs: Vec<WorkflowJob>,
}

impl RunJobs {
    fn new(
        reference: WorkflowReference,
        first_check: ExternalCheck,
        metadata: Option<WorkflowMetadata>,
    ) -> Self {
        Self {
            reference,
            first_check,
            metadata,
            seen: HashSet::new(),
            jobs: Vec::new(),
        }
    }

    fn finish(self) -> WorkflowRun {
        let (mut status, mut conclusion) = workflow_state(&self.jobs, &self.first_check);
        let mut name = self.reference.name.unwrap_or(self.first_check.name);
        let mut details_url = self.reference.url.or(self.first_check.details_url);
        if let Some(metadata) = self.metadata {
            if status.eq_ignore_ascii_case("completed")
                && let Some(reported) = metadata.status
            {
                status = reported.to_lowercase();
            }
            conclusion = if status == "completed" {
                metadata.conclusion.or(conclusion)
            } else {
                None
            };
            name = metadata.name.unwrap_or(name);
            details_url = metadata.url.or(details_url);
        }
        WorkflowRun {
            id: self.reference.id,
            name,
            status,
            conclusion,
            details_url,
            jobs: self.jobs,
        }
    }
}

fn workflow_state(jobs: &[WorkflowJob], check: &ExternalCheck) -> (String, Option<String>) {
    if jobs.is_empty() {
        return (check.status.clone(), check.conclusion.clone());
    }
    if jobs
        .iter()
        .any(|job| job.status.eq_ignore_ascii_case("in_progress"))
    {
        return ("in_progress".into(), None);
    }
    if let Some(job) = jobs
        .iter()
        .find(|job| !job.status.eq_ignore_ascii_case("completed"))
    {
        return (job.status.clone(), None);
    }
    let mut preferred = None;
    for conclusion in jobs.iter().filter_map(|job| job.conclusion.as_ref()) {
        let conclusion = conclusion.to_lowercase();
        match conclusion.as_str() {
            "success" => preferred = Some(conclusion),
            "skipped" | "neutral" => {
                if preferred.is_none() {
                    preferred = Some(conclusion);
                }
            }
            _ => return ("completed".into(), Some(conclusion)),
        }
    }
    ("completed".into(), preferred)
}

fn matches_repository(address: &DashboardAddress, owner: &str, repo: &str) -> bool {
    owner.eq_ignore_ascii_case(&address.owner) && repo.eq_ignore_ascii_case(&address.repository)
}

fn external_job_target(
    address: &DashboardAddress,
    url: &DetailUrlParts,
) -> Option<ActionsJobTarget> {
    if url.scheme.as_deref() != Some("https")
        || !url
            .host
            .as_ref()
            .is_some_and(|host| host.eq_ignore_ascii_case("github.com"))
        || !matches!(url.port, None | Some(443))
        || url.has_user_info
    {
        return None;
    }
    let parts: Vec<_> = url.encoded_path.split('/').collect();
    let (owner, repo, run, job) = match parts.as_slice() {
        ["", owner, repo, "runs", job] => (*owner, *repo, None, *job),
        ["", owner, repo, "runs", run, "job" | "jobs", job]
        | ["", owner, repo, "actions", "runs", run, "job" | "jobs", job] => {
            (*owner, *repo, Some(positive_id(run)?), *job)
        }
        _ => return None,
    };
    matches_repository(address, owner, repo).then_some(ActionsJobTarget {
        job_id: positive_id(job)?,
        run_id: run,
    })
}

fn positive_id(value: &str) -> Option<i64> {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| value.parse().ok())
        .flatten()
        .filter(|id| *id > 0)
}
