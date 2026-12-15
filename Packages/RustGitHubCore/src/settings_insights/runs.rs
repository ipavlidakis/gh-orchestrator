//! Capped workflow run reads for one Actions Insights period.

use super::{CompletedRecord, Dashboard, DateInterval, ResultCaps, aggregate};
use crate::reads::{Origin, ReadKind, ReadRequest, SessionIdentity};
use crate::settings_catalog::Repository;
use crate::settings_catalog::response::{ResponseDecoder, ResponseError};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) const PER_PAGE: usize = 100;
pub(super) const REST_CONCURRENCY: usize = 8;

/// A loader configuration or page could not be admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InsightsReadError {
    InvalidInterval,
    UnexpectedPage,
    InvalidResponse,
    RetiredCredentials,
}

/// The decoded fields from GitHub's workflow-run response used by Insights.
pub struct RawRun {
    pub id: i64,
    pub node_id: Option<String>,
    pub status: String,
    pub conclusion: Option<String>,
    pub updated_at: Option<SystemTime>,
    pub run_started_at: Option<SystemTime>,
    pub created_at: Option<SystemTime>,
}

pub struct RunPage {
    pub total_count: Option<i64>,
    pub runs: Vec<RawRun>,
}

pub struct RunRequest {
    pub page: usize,
    pub read: ReadRequest,
}

/// Plans one sequence of workflow-run reads. Admit requests and route each
/// response once through the same pinned authenticated read scope. Drop the
/// loader on cancellation, scope retirement, or transport/decode failure.
pub struct RunLoader {
    rest: InsightsRest,
    session: SessionIdentity,
    workflow_id: i64,
    interval: DateInterval,
    created: String,
    maximum_runs: usize,
    maximum_pages: usize,
    next_pages: RangeInclusive<usize>,
    in_flight: BTreeSet<usize>,
    pages: BTreeMap<usize, Vec<RawRun>>,
    total_count: Option<i64>,
    sequential: bool,
}

impl RunLoader {
    /// The caller resolves the Swift reporting period and calendar, and supplies
    /// the encoded REST base path and admitted credential identity. Query bounds
    /// are UTC whole seconds. The original interval remains in the aggregate.
    pub fn new(
        origin: Origin,
        api_prefix: &str,
        repository: Repository,
        workflow_id: i64,
        interval: DateInterval,
        maximum_runs: usize,
        session: SessionIdentity,
    ) -> Result<Self, InsightsReadError> {
        if interval.start > interval.end {
            return Err(InsightsReadError::InvalidInterval);
        }
        let created = format!(
            "{}..{}",
            utc_second(interval.start)?,
            utc_second(interval.end)?
        );
        let maximum_runs = maximum_runs.max(1);
        Ok(Self {
            rest: InsightsRest::new(origin, api_prefix, repository),
            session,
            workflow_id,
            interval,
            created,
            maximum_runs,
            maximum_pages: maximum_runs.div_ceil(PER_PAGE),
            next_pages: 1..=1,
            in_flight: BTreeSet::new(),
            pages: BTreeMap::new(),
            total_count: None,
            sequential: true,
        })
    }

    /// Take pages ready for admission. Known totals use up to eight in flight.
    /// An unknown first-page total follows full pages one at a time.
    pub fn requests(&mut self) -> Vec<RunRequest> {
        let width = if self.sequential { 1 } else { REST_CONCURRENCY };
        (0..width - self.in_flight.len())
            .filter_map(|_| self.next_pages.next())
            .map(|page| {
                self.in_flight.insert(page);
                let path = format!(
                    "/workflows/{}/runs?per_page={PER_PAGE}&page={page}&created={}",
                    self.workflow_id, self.created,
                );
                RunRequest {
                    page,
                    read: self.rest.get(&path, "listWorkflowRuns"),
                }
            })
            .collect()
    }

    /// Admit a typed response for an issued page. Raw rows stay in page order
    /// even if the remaining pages complete out of order.
    pub fn accept(&mut self, page: usize, response: RunPage) -> Result<(), InsightsReadError> {
        if !self.in_flight.remove(&page) {
            return Err(InsightsReadError::UnexpectedPage);
        }
        let full = response.runs.len() == PER_PAGE;
        if self.sequential {
            self.total_count = response.total_count.or(self.total_count);
            if full && page < self.maximum_pages {
                if page == 1
                    && let Some(total) = self.total_count
                {
                    self.sequential = false;
                    let pages = usize::try_from(total).unwrap_or(0).div_ceil(PER_PAGE);
                    self.next_pages = 2..=pages.min(self.maximum_pages);
                } else {
                    self.next_pages = page + 1..=page + 1;
                }
            }
        }
        self.pages.insert(page, response.runs);
        Ok(())
    }

    /// Decode an issued page after the driver rechecks its pinned read scope
    /// and selection. Check the current credential and pending page before
    /// inspecting the response bytes.
    pub fn accept_raw(
        &mut self,
        session: SessionIdentity,
        page: usize,
        payload: &[u8],
        decoder: &ResponseDecoder<'_>,
    ) -> Result<(), ResponseError> {
        if self.session != session {
            return Err(ResponseError::Admission(
                InsightsReadError::RetiredCredentials,
            ));
        }
        if !self.in_flight.contains(&page) {
            return Err(ResponseError::Admission(InsightsReadError::UnexpectedPage));
        }
        self.accept(page, decoder.runs(payload)?)
            .map_err(ResponseError::Admission)
    }

    /// Return the admitted runs only after every planned page is received.
    pub fn finish(self) -> Option<WorkflowRuns> {
        if !self.is_finished() {
            return None;
        }
        let retained: Vec<_> = self
            .pages
            .into_values()
            .flatten()
            .take(self.maximum_runs)
            .collect();
        let capped = exceeds(self.total_count, retained.len());
        Some(WorkflowRuns {
            rest: self.rest,
            session: self.session,
            interval: self.interval,
            capped,
            runs: retained
                .into_iter()
                .filter_map(WorkflowRun::admit)
                .collect(),
        })
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.in_flight.is_empty() && self.next_pages.is_empty()
    }
}

/// Result of the capped run read. Use it for workflow metrics or job planning.
pub struct WorkflowRuns {
    pub(super) rest: InsightsRest,
    pub(super) session: SessionIdentity,
    pub(super) interval: DateInterval,
    pub(super) capped: bool,
    pub(super) runs: Vec<WorkflowRun>,
}

impl WorkflowRuns {
    /// Project workflow-level metrics using day boundaries from the same
    /// reporting calendar that supplied the request interval.
    pub fn dashboard(&self, start_of_day: impl Fn(SystemTime) -> SystemTime) -> Dashboard {
        let records: Vec<_> = self.runs.iter().map(|run| run.record).collect();
        aggregate(
            self.interval,
            &records,
            ResultCaps {
                workflow_runs: self.capped,
                jobs: false,
            },
            start_of_day,
        )
    }
}

pub(super) struct WorkflowRun {
    pub(super) id: i64,
    pub(super) node_id: Option<String>,
    pub(super) record: CompletedRecord,
}

impl WorkflowRun {
    fn admit(run: RawRun) -> Option<Self> {
        let conclusion = run.conclusion.as_deref()?.trim();
        if run.status != "completed" || conclusion.is_empty() {
            return None;
        }
        Some(Self {
            id: run.id,
            node_id: run.node_id,
            record: CompletedRecord::new(
                run.updated_at?,
                run.run_started_at.or(run.created_at),
                conclusion.eq_ignore_ascii_case("success"),
            ),
        })
    }
}

#[derive(Clone)]
pub(super) struct InsightsRest {
    origin: Origin,
    base: String,
    pub(super) repository_key: String,
}

impl InsightsRest {
    fn new(origin: Origin, api_prefix: &str, repository: Repository) -> Self {
        Self {
            origin,
            base: format!(
                "{}/repos/{}/actions",
                api_prefix.trim_end_matches('/'),
                repository.full_name()
            ),
            repository_key: repository.full_name().to_ascii_lowercase(),
        }
    }

    pub(super) fn get(&self, path: &str, operation: &str) -> ReadRequest {
        ReadRequest::new(
            self.origin.clone(),
            format!("{}{path}", self.base),
            operation,
            ReadKind::Rest,
            None,
        )
        .with_header("accept", "application/json")
    }
}

pub(super) fn exceeds(total: Option<i64>, count: usize) -> bool {
    total
        .and_then(|total| usize::try_from(total).ok())
        .is_some_and(|total| total > count)
}

fn utc_second(time: SystemTime) -> Result<String, InsightsReadError> {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => i128::from(elapsed.as_secs()),
        Err(early) => {
            let elapsed = early.duration();
            -i128::from(elapsed.as_secs()) - i128::from(elapsed.subsec_nanos() != 0)
        }
    };
    let day = days_before_year(1970) + seconds.div_euclid(86_400);
    if !(0..days_before_year(10_000)).contains(&day) {
        return Err(InsightsReadError::InvalidInterval);
    }

    // Locate the UTC calendar year from its ordinal day in the Gregorian calendar.
    let (mut year, mut next_year) = (1, 10_000);
    while next_year - year > 1 {
        let middle = (year + next_year) / 2;
        if days_before_year(middle) <= day {
            year = middle;
        } else {
            next_year = middle;
        }
    }
    let leap = days_before_year(year + 1) - days_before_year(year) == 366;
    let months = [
        31,
        28 + i128::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut day_of_month = day - days_before_year(year) + 1;
    let mut month = 1;
    for days in months {
        if day_of_month <= days {
            break;
        }
        day_of_month -= days;
        month += 1;
    }
    let seconds = seconds.rem_euclid(86_400);
    Ok(format!(
        "{year:04}-{month:02}-{day_of_month:02}T{:02}:{:02}:{:02}Z",
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    ))
}

fn days_before_year(year: i128) -> i128 {
    let year = year - 1;
    365 * year + year / 4 - year / 100 + year / 400
}
