use super::repository::Pages;
use super::response::{AssociatedRun, Decoder, Failure, JobsPage, Row, Suite};
use super::{RepositoryRequest, ResponseFields, Signal};
use crate::notifications::{Job, Workflow, normalized_name};
use crate::settings_catalog::Repository;
use std::collections::{HashMap, HashSet, VecDeque};

/// A checked run association from the PR head's check suites. Preserve the repository from
/// the suite's resource path, including a fork, and the original workflow name for display.
#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) struct Reference {
    pub repository: String,
    pub id: i64,
    name: String,
}

impl Reference {
    fn new(run: AssociatedRun) -> Result<Self, Failure> {
        let chunks: Vec<_> = run
            .resource_path
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        let &[owner, name, "actions", "runs", id] = chunks.as_slice() else {
            return Err(Failure::Invalid);
        };
        let repository =
            Repository::parse(&format!("{owner}/{name}")).map_err(|_| Failure::Invalid)?;
        let id = id
            .parse::<i64>()
            .ok()
            .filter(|&id| id > 0)
            .ok_or(Failure::Invalid)?;
        Ok(Self {
            repository: repository.full_name().to_owned(),
            id,
            name: run.workflow_name,
        })
    }
}

pub(super) enum ActionStep {
    Suites {
        row: usize,
        number: i64,
        head: String,
        cursor: String,
        pages: Pages<Suite, String>,
    },
    Run {
        work: RowWork,
        reference: Reference,
    },
    Jobs {
        work: RowWork,
        reference: Reference,
        run: Workflow,
        page: usize,
        pages: Pages<Job, i64>,
    },
}

impl ActionStep {
    pub fn row(&self) -> usize {
        match self {
            Self::Suites { row, .. } => *row,
            Self::Run { work, .. } | Self::Jobs { work, .. } => work.row,
        }
    }
}

pub(super) enum Progress {
    Next(ActionStep),
    Done {
        row: usize,
        workflows: Vec<Workflow>,
    },
}

pub(super) struct RowWork {
    row: usize,
    references: VecDeque<Reference>,
    workflows: Vec<Workflow>,
}

pub(super) struct Actions {
    cached: HashMap<Reference, Option<Workflow>>,
    max_runs: usize,
    max_pages: usize,
    pub runs_complete: bool,
    pub jobs_complete: bool,
}

impl Actions {
    pub fn new(max_runs: usize, max_pages: usize) -> Self {
        Self {
            cached: HashMap::new(),
            max_runs,
            max_pages,
            runs_complete: true,
            jobs_complete: true,
        }
    }

    pub fn start(&mut self, row: usize, item: &mut Row, request: &RepositoryRequest) -> Progress {
        let number = item.pull_request.number;
        let head = item.discovery.head.take();
        let commit = item.discovery.commit.take();
        let (Some(head), Some(commit)) = (head, commit) else {
            return self.incomplete_row(row);
        };
        if number <= 0 || head.is_empty() || commit.oid != head {
            return self.incomplete_row(row);
        }
        let Some(first) = commit.suites else {
            return Progress::Done {
                row,
                workflows: Vec::new(),
            };
        };
        let mut pages = Pages::default();
        match pages.push(first, |suite| suite.id.clone(), self.max_pages) {
            Ok(Some(cursor)) => Progress::Next(ActionStep::Suites {
                row,
                number,
                head,
                cursor,
                pages,
            }),
            Ok(None) => self.finish_suites(row, pages.items, request),
            Err(_) => self.incomplete_row(row),
        }
    }

    pub fn complete(
        &mut self,
        step: ActionStep,
        bytes: &[u8],
        decoder: &Decoder<'_, impl ResponseFields>,
        request: &RepositoryRequest,
    ) -> Progress {
        match step {
            ActionStep::Suites {
                row,
                number,
                head,
                mut pages,
                ..
            } => {
                let cursor = decoder
                    .suites(bytes, &head)
                    .and_then(|next| pages.push(next, |suite| suite.id.clone(), self.max_pages));
                match cursor {
                    Ok(Some(cursor)) => Progress::Next(ActionStep::Suites {
                        row,
                        number,
                        head,
                        cursor,
                        pages,
                    }),
                    Ok(None) => self.finish_suites(row, pages.items, request),
                    Err(_) => self.incomplete_row(row),
                }
            }
            ActionStep::Run { work, reference } => {
                match decoder.workflow(bytes, reference.id, &reference.name) {
                    Ok(run) if request.requests(Signal::WorkflowJobs) => {
                        Progress::Next(ActionStep::Jobs {
                            work,
                            reference,
                            run,
                            page: 1,
                            pages: Pages::default(),
                        })
                    }
                    Ok(run) => self.store(work, reference, Some(run), true),
                    Err(_) => self.store(work, reference, None, false),
                }
            }
            ActionStep::Jobs {
                work,
                reference,
                mut run,
                page,
                mut pages,
            } => {
                let next = decoder
                    .jobs(bytes)
                    .and_then(|response| Self::accept_jobs(&mut pages, response));
                match next {
                    Ok(true) => {
                        let name = normalized_name(&reference.name);
                        run.jobs = pages
                            .items
                            .into_iter()
                            .filter(|job| request.filters.matches_job(&name, &job.name))
                            .collect();
                        self.store(work, reference, Some(run), true)
                    }
                    Ok(false) if page < self.max_pages => Progress::Next(ActionStep::Jobs {
                        work,
                        reference,
                        run,
                        page: page + 1,
                        pages,
                    }),
                    _ => self.store(work, reference, Some(run), false),
                }
            }
        }
    }

    pub fn reject(&mut self, step: ActionStep) -> Progress {
        match step {
            ActionStep::Suites { row, .. } => self.incomplete_row(row),
            ActionStep::Run { work, reference } => self.store(work, reference, None, false),
            ActionStep::Jobs {
                work,
                reference,
                run,
                ..
            } => self.store(work, reference, Some(run), false),
        }
    }

    fn accept_jobs(pages: &mut Pages<Job, i64>, response: JobsPage) -> Result<bool, Failure> {
        let empty = response.jobs.is_empty();
        pages.append(response.total, response.jobs.into_iter().map(Some), |job| {
            job.id
        })?;
        let done = pages.items.len() == response.total;
        if !done && empty {
            return Err(Failure::Invalid);
        }
        Ok(done)
    }

    fn finish_suites(
        &mut self,
        row: usize,
        suites: Vec<Suite>,
        request: &RepositoryRequest,
    ) -> Progress {
        let mut seen = HashSet::new();
        let mut references = VecDeque::new();
        // Validate the entire discovery before issuing REST work, even for filtered workflows.
        for run in suites.into_iter().filter_map(|suite| suite.run) {
            let Ok(reference) = Reference::new(run) else {
                return self.incomplete_row(row);
            };
            if request
                .filters
                .matches_workflow(&normalized_name(&reference.name))
                && seen.insert(reference.clone())
            {
                references.push_back(reference);
            }
        }
        self.next_run(RowWork {
            row,
            references,
            workflows: Vec::new(),
        })
    }

    fn next_run(&mut self, mut work: RowWork) -> Progress {
        while let Some(reference) = work.references.pop_front() {
            if let Some(workflow) = self.cached.get(&reference) {
                work.workflows.extend(workflow.iter().cloned());
                continue;
            }
            if self.cached.len() < self.max_runs {
                return Progress::Next(ActionStep::Run { work, reference });
            }
            self.runs_complete = false;
            self.jobs_complete = false;
        }
        Progress::Done {
            row: work.row,
            workflows: work.workflows,
        }
    }

    fn store(
        &mut self,
        mut work: RowWork,
        reference: Reference,
        workflow: Option<Workflow>,
        jobs_complete: bool,
    ) -> Progress {
        self.runs_complete &= workflow.is_some();
        self.jobs_complete &= jobs_complete;
        work.workflows.extend(workflow.iter().cloned());
        self.cached.insert(reference, workflow);
        self.next_run(work)
    }

    fn incomplete_row(&mut self, row: usize) -> Progress {
        self.runs_complete = false;
        self.jobs_complete = false;
        Progress::Done {
            row,
            workflows: Vec::new(),
        }
    }
}
