use super::{CatalogCollation, CatalogError, Job};
use std::collections::HashSet;

const DEFAULT_JOBS_PER_PAGE: usize = 30;

pub(super) struct JobPages {
    pub(super) run_id: i64,
    seen: HashSet<i64>,
    names: Vec<String>,
    complete: bool,
}

impl JobPages {
    pub(super) fn new(run_id: i64) -> Self {
        Self {
            run_id,
            seen: HashSet::new(),
            names: Vec::new(),
            complete: false,
        }
    }

    /// Returns whether another page is required for this sampled run.
    pub(super) fn advance(
        &mut self,
        total_count: Option<i64>,
        jobs: Vec<Job>,
    ) -> Result<bool, CatalogError> {
        let raw_count = jobs.len();
        let previous_count = self.seen.len();
        for job in jobs {
            if self.seen.insert(job.id) {
                self.names.push(job.name);
            }
        }
        let has_more = match total_count {
            Some(count) => usize::try_from(count).is_ok_and(|count| self.seen.len() < count),
            None => raw_count == DEFAULT_JOBS_PER_PAGE,
        };
        if has_more && previous_count == self.seen.len() {
            return Err(CatalogError::InvalidResponse);
        }
        self.complete = !has_more;
        Ok(has_more)
    }

    pub(super) fn is_complete(&self) -> bool {
        self.complete
    }
}

pub(super) fn names(runs: &mut [JobPages], collation: &impl CatalogCollation) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut names = Vec::new();
    for run in runs {
        for name in run.names.drain(..) {
            let trimmed = name.trim();
            if !trimmed.is_empty() && seen.insert(collation.name_key(trimmed)) {
                names.push(trimmed.to_owned());
            }
        }
    }
    names.sort_by(|left, right| collation.display_names(left, right));
    names
}
