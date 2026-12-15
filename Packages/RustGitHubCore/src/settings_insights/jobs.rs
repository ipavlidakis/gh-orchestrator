//! Selected-job reads and the credential-scoped cache used by Actions Insights.

use super::runs::{
    InsightsReadError, InsightsRest, PER_PAGE, REST_CONCURRENCY, WorkflowRuns, exceeds,
};
use super::{CompletedRecord, Dashboard, DateInterval, ResultCaps, aggregate};
use crate::json::append_json_string;
use crate::reads::{Origin, ReadKind, ReadRequest, SessionIdentity};
use crate::settings_catalog::response::{ResponseDecoder, ResponseError};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::SystemTime;

const BATCH_SIZE: usize = 50;
const BATCH_CONCURRENCY: usize = 4;
const MAX_CACHE_ENTRIES: usize = 5_000;
const CHECK_RUN_LIMIT: i64 = 100;

/// Decoded job/check-run fields shared by the two Insights sources.
pub struct RawJob {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub started_at: Option<SystemTime>,
    pub completed_at: Option<SystemTime>,
}

pub struct RestJobPage {
    pub total_count: Option<i64>,
    pub jobs: Vec<RawJob>,
}

/// The typed GraphQL check-run connection for one run. Preserve missing
/// connections, absent node arrays, and null nodes when mapping the response.
pub struct CheckRuns {
    pub total_count: Option<i64>,
    pub nodes: Option<Vec<Option<RawJob>>>,
}

/// The job read to admit through the already pinned authenticated scope.
pub enum JobRequest {
    GraphQl(CheckRunBatch),
    Rest(RestJobRequest),
}

/// Typed GraphQL POST descriptor for the configured GraphQL endpoint.
pub struct CheckRunBatch {
    pub batch: usize,
    pub node_ids: Vec<String>,
}

impl CheckRunBatch {
    pub const OPERATION: &str = "batchWorkflowRunChecks";

    pub fn query(&self) -> &'static str {
        include_str!("check_runs.graphql").trim_end()
    }

    /// Serialize the sorted Swift GraphQL envelope for this batch. The
    /// transport supplies authentication under the pinned read scope.
    pub fn request(&self, origin: Origin, target: &str) -> ReadRequest {
        let mut body = String::from("{\"query\":");
        append_json_string(&mut body, self.query());
        body.push_str(",\"variables\":{\"ids\":[");
        for (index, node_id) in self.node_ids.iter().enumerate() {
            if index != 0 {
                body.push(',');
            }
            append_json_string(&mut body, node_id);
        }
        body.push_str("]}}");
        ReadRequest::new(
            origin,
            target,
            Self::OPERATION,
            ReadKind::GraphQl,
            Some(body.into_bytes()),
        )
        .with_header("accept", "application/json")
        .with_header("content-type", "application/json")
    }
}

pub struct RestJobRequest {
    pub run_index: usize,
    pub page: usize,
    pub read: ReadRequest,
}

/// Cache for one admitted credential generation. Replace it on account
/// retirement. Display selection and report period do not participate in keys.
pub struct JobCache {
    session: SessionIdentity,
    entries: HashMap<CacheKey, Arc<JobFetch>>,
}

impl JobCache {
    pub fn new(session: SessionIdentity) -> Self {
        Self {
            session,
            entries: HashMap::new(),
        }
    }

    pub(crate) fn session(&self) -> SessionIdentity {
        self.session
    }

    fn store(&mut self, key: CacheKey, fetch: Arc<JobFetch>) {
        if self.entries.len() >= MAX_CACHE_ENTRIES && !self.entries.contains_key(&key) {
            self.entries.clear();
        }
        self.entries.insert(key, fetch);
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct CacheKey {
    repository: String,
    run_id: i64,
    completion: SystemTime,
    source: Source,
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum Source {
    GraphQl(String),
    Rest(usize),
}

/// Plans cached, batched and paged job reads for an admitted run result. Route
/// the typed pages through this loader only for the issuing read scope and
/// selection. Drop the loader on cancellation, retirement, or read failure.
pub struct JobLoader {
    rest: InsightsRest,
    interval: DateInterval,
    run_cap: bool,
    selected_job: String,
    session: SessionIdentity,
    keys: Vec<CacheKey>,
    results: Vec<Option<Arc<JobFetch>>>,
    batches: Vec<Vec<usize>>,
    next_batch: usize,
    pending_batches: BTreeSet<usize>,
    rest_queue: VecDeque<usize>,
    rest_loading: BTreeMap<usize, RestLoad>,
}

impl JobLoader {
    /// Returns `None` for a blank selection. In that case use workflow-level
    /// metrics directly, with no job requests. The run result and job cache
    /// must belong to the same admitted credential generation.
    pub fn new(
        runs: &WorkflowRuns,
        selection: Option<&str>,
        maximum_rest_pages: usize,
        cache: &JobCache,
    ) -> Result<Option<Self>, InsightsReadError> {
        let selection = selection.map(str::trim).unwrap_or_default();
        if selection.is_empty() {
            return Ok(None);
        }
        if runs.session != cache.session {
            return Err(InsightsReadError::RetiredCredentials);
        }
        let mut keys = Vec::new();
        let mut results = Vec::new();
        let mut batchable = Vec::new();
        let mut rest_queue = VecDeque::new();
        for (index, run) in runs.runs.iter().enumerate() {
            let source = match &run.node_id {
                Some(id) => Source::GraphQl(id.clone()),
                None => Source::Rest(maximum_rest_pages.max(1)),
            };
            let key = CacheKey {
                repository: runs.rest.repository_key.clone(),
                run_id: run.id,
                completion: run.record.completed_at,
                source,
            };
            let hit = cache.entries.get(&key).cloned();
            if hit.is_none() {
                match &key.source {
                    Source::GraphQl(_) => batchable.push(index),
                    Source::Rest(_) => rest_queue.push_back(index),
                }
            }
            keys.push(key);
            results.push(hit);
        }
        Ok(Some(Self {
            rest: runs.rest.clone(),
            interval: runs.interval,
            run_cap: runs.capped,
            selected_job: selection.into(),
            session: cache.session,
            keys,
            results,
            batches: batchable.chunks(BATCH_SIZE).map(<[_]>::to_vec).collect(),
            next_batch: 0,
            pending_batches: BTreeSet::new(),
            rest_queue,
            rest_loading: BTreeMap::new(),
        }))
    }

    /// Take requests ready for admission. Resolve GraphQL (four batches in
    /// flight) first, then REST (eight runs in flight, one page per run).
    pub fn requests(&mut self) -> Vec<JobRequest> {
        if self.next_batch < self.batches.len() || !self.pending_batches.is_empty() {
            let end = (self.next_batch + BATCH_CONCURRENCY - self.pending_batches.len())
                .min(self.batches.len());
            let result = (self.next_batch..end)
                .map(|batch| {
                    self.pending_batches.insert(batch);
                    JobRequest::GraphQl(CheckRunBatch {
                        batch,
                        node_ids: self.batches[batch]
                            .iter()
                            .map(|&index| {
                                let Source::GraphQl(id) = &self.keys[index].source else {
                                    unreachable!()
                                };
                                id.clone()
                            })
                            .collect(),
                    })
                })
                .collect();
            self.next_batch = end;
            return result;
        }

        while self.rest_loading.len() < REST_CONCURRENCY {
            let Some(index) = self.rest_queue.pop_front() else {
                break;
            };
            self.rest_loading.insert(index, RestLoad::new());
        }
        self.rest_loading
            .iter_mut()
            .filter_map(|(&run_index, state)| {
                if state.awaiting {
                    return None;
                }
                state.awaiting = true;
                let page = state.page;
                let run_id = self.keys[run_index].run_id;
                let path = format!("/runs/{run_id}/jobs?per_page={PER_PAGE}&page={page}");
                Some(JobRequest::Rest(RestJobRequest {
                    run_index,
                    page,
                    read: self.rest.get(&path, "listWorkflowRunJobs"),
                }))
            })
            .collect()
    }

    /// Admit a positional GraphQL batch. Wrong outer cardinality fails the
    /// batch before writing cache entries. Refresh incomplete slices on a
    /// subsequent load while retaining complete capped slices.
    pub fn accept_batch(
        &mut self,
        batch: usize,
        nodes: Vec<Option<CheckRuns>>,
        cache: &mut JobCache,
    ) -> Result<(), InsightsReadError> {
        self.check_cache(cache)?;
        if !self.pending_batches.contains(&batch) {
            return Err(InsightsReadError::UnexpectedPage);
        }
        let indexes = &self.batches[batch];
        if indexes.len() != nodes.len() {
            return Err(InsightsReadError::InvalidResponse);
        }
        self.pending_batches.remove(&batch);
        for (&index, node) in indexes.iter().zip(nodes) {
            let (fetch, cacheable) = JobFetch::checks(node);
            let fetch = Arc::new(fetch);
            if cacheable {
                cache.store(self.keys[index].clone(), Arc::clone(&fetch));
            }
            self.results[index] = Some(fetch);
        }
        Ok(())
    }

    /// Decode a response only for an outstanding batch and current cache.
    /// The driver must also recheck the read scope and selection.
    pub fn accept_raw_batch(
        &mut self,
        batch: usize,
        payload: &[u8],
        cache: &mut JobCache,
        decoder: &ResponseDecoder<'_>,
    ) -> Result<(), ResponseError> {
        self.check_cache(cache).map_err(ResponseError::Admission)?;
        if !self.pending_batches.contains(&batch) {
            return Err(ResponseError::Admission(InsightsReadError::UnexpectedPage));
        }
        self.accept_batch(batch, decoder.check_runs(payload)?, cache)
            .map_err(ResponseError::Admission)
    }

    /// Admit one REST jobs page. Follow full pages up to the requested bound
    /// and assess the cap against raw jobs before filtering by selected name.
    pub fn accept_rest(
        &mut self,
        run_index: usize,
        page: usize,
        response: RestJobPage,
        cache: &mut JobCache,
    ) -> Result<(), InsightsReadError> {
        self.check_cache(cache)?;
        let state = self
            .rest_loading
            .get_mut(&run_index)
            .filter(|state| state.awaiting && state.page == page)
            .ok_or(InsightsReadError::UnexpectedPage)?;
        let key = &self.keys[run_index];
        let Source::Rest(maximum_pages) = key.source else {
            unreachable!()
        };
        let full = response.jobs.len() == PER_PAGE;
        state.total_count = response.total_count.or(state.total_count);
        state
            .jobs
            .extend(response.jobs.into_iter().map(NamedJob::from));
        if full && page < maximum_pages {
            state.page += 1;
            state.awaiting = false;
        } else {
            let state = self.rest_loading.remove(&run_index).unwrap();
            let capped = exceeds(state.total_count, state.jobs.len());
            let fetch = Arc::new(JobFetch {
                jobs: state.jobs,
                capped,
            });
            cache.store(key.clone(), Arc::clone(&fetch));
            self.results[run_index] = Some(fetch);
        }
        Ok(())
    }

    /// Decode an outstanding REST page after checking the issuing run slot and
    /// current cache. The driver also rechecks the read scope and selection.
    pub fn accept_raw_rest(
        &mut self,
        run_index: usize,
        page: usize,
        payload: &[u8],
        cache: &mut JobCache,
        decoder: &ResponseDecoder<'_>,
    ) -> Result<(), ResponseError> {
        self.check_cache(cache).map_err(ResponseError::Admission)?;
        if !self
            .rest_loading
            .get(&run_index)
            .is_some_and(|state| state.awaiting && state.page == page)
        {
            return Err(ResponseError::Admission(InsightsReadError::UnexpectedPage));
        }
        self.accept_rest(run_index, page, decoder.rest_jobs(payload)?, cache)
            .map_err(ResponseError::Admission)
    }

    /// Produce the selected-job dashboard once all runs have results. Supply
    /// Foundation's case-insensitive name equality and the day boundaries of
    /// the reporting calendar. Recheck the read scope before publication.
    pub fn finish(
        self,
        equal_names: impl Fn(&str, &str) -> bool,
        start_of_day: impl Fn(SystemTime) -> SystemTime,
    ) -> Option<Dashboard> {
        let mut records = Vec::new();
        let mut job_cap = false;
        for result in self.results {
            let fetch = result?;
            job_cap |= fetch.capped;
            records.extend(fetch.jobs.iter().filter_map(|job| {
                job.record
                    .filter(|_| equal_names(&job.name, &self.selected_job))
            }));
        }
        Some(aggregate(
            self.interval,
            &records,
            ResultCaps {
                workflow_runs: self.run_cap,
                jobs: job_cap,
            },
            start_of_day,
        ))
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.next_batch == self.batches.len()
            && self.pending_batches.is_empty()
            && self.rest_queue.is_empty()
            && self.rest_loading.is_empty()
    }

    fn check_cache(&self, cache: &JobCache) -> Result<(), InsightsReadError> {
        if self.session != cache.session {
            return Err(InsightsReadError::RetiredCredentials);
        }
        Ok(())
    }
}

struct RestLoad {
    page: usize,
    awaiting: bool,
    total_count: Option<i64>,
    jobs: Vec<NamedJob>,
}

impl RestLoad {
    fn new() -> Self {
        Self {
            page: 1,
            awaiting: false,
            total_count: None,
            jobs: Vec::new(),
        }
    }
}

struct JobFetch {
    jobs: Vec<NamedJob>,
    capped: bool,
}

impl JobFetch {
    fn checks(connection: Option<CheckRuns>) -> (Self, bool) {
        let (total, nodes) = connection.map_or((None, None), |connection| {
            (connection.total_count, connection.nodes)
        });
        let raw_count = nodes.as_ref().map(Vec::len);
        let jobs: Vec<_> = nodes
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .map(NamedJob::from)
            .collect();
        let expected = total.and_then(|total| usize::try_from(total.min(CHECK_RUN_LIMIT)).ok());
        let complete = raw_count == Some(jobs.len())
            && expected == Some(jobs.len())
            && jobs.iter().all(|job| job.record.is_some());
        let capped = exceeds(total, jobs.len());
        (Self { jobs, capped }, complete)
    }
}

struct NamedJob {
    name: String,
    record: Option<CompletedRecord>,
}

impl From<RawJob> for NamedJob {
    fn from(job: RawJob) -> Self {
        let record = job
            .conclusion
            .as_deref()
            .map(str::trim)
            .filter(|conclusion| {
                !conclusion.is_empty() && job.status.eq_ignore_ascii_case("completed")
            })
            .zip(job.completed_at)
            .map(|(conclusion, end)| {
                CompletedRecord::new(
                    end,
                    job.started_at,
                    conclusion.eq_ignore_ascii_case("success"),
                )
            });
        Self {
            name: job.name,
            record,
        }
    }
}
