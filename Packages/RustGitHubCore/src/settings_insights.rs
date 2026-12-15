//! Offline reads and aggregation for the Settings Actions Insights report.

pub mod jobs;
pub mod runs;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

/// The request interval resolved from the reference instant and reporting calendar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DateInterval {
    pub start: SystemTime,
    pub end: SystemTime,
}

/// A completed workflow run or selected job admitted by the caller's loader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompletedRecord {
    completed_at: SystemTime,
    is_success: bool,
    duration: Option<Duration>,
}

impl CompletedRecord {
    /// Use the record's own completion and optional start. A missing or later
    /// start leaves its duration unknown. Set `is_success` for a success
    /// conclusion and clear it for every other included conclusion.
    pub fn new(completed_at: SystemTime, started_at: Option<SystemTime>, is_success: bool) -> Self {
        Self {
            completed_at,
            is_success,
            duration: started_at.and_then(|start| completed_at.duration_since(start).ok()),
        }
    }
}

/// Indicates which source reported more results than the loader retained.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ResultCaps {
    pub workflow_runs: bool,
    pub jobs: bool,
}

/// Summary metrics for the report or for one reporting day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub success_count: usize,
    pub failure_count: usize,
    pub average_duration_seconds: Option<f64>,
}

impl Metrics {
    /// The number of included completed records.
    pub fn total_count(self) -> usize {
        self.success_count + self.failure_count
    }

    /// Fraction of included records that succeeded, absent for an empty result.
    pub fn success_rate(self) -> Option<f64> {
        let total = self.total_count();
        (total > 0).then(|| self.success_count as f64 / total as f64)
    }

    /// Fraction of included records with any other conclusion, absent for an empty result.
    pub fn failure_rate(self) -> Option<f64> {
        let total = self.total_count();
        (total > 0).then(|| self.failure_count as f64 / total as f64)
    }
}

/// Metrics for records that completed on the same reporting day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DailyMetrics {
    pub day_start: SystemTime,
    pub metrics: Metrics,
}

/// Aggregate results for a workflow or selected job within a requested period.
#[derive(Debug, PartialEq)]
pub struct Dashboard {
    pub date_interval: DateInterval,
    pub summary: Metrics,
    /// Chronologically ordered points for days with included records.
    pub data_points: Vec<DailyMetrics>,
    pub result_caps: ResultCaps,
}

/// Aggregate the loader's records. Supply the start of each completion day
/// using the same reporting calendar and time zone used to resolve the interval.
/// The interval describes the workflow creation query. All admitted completions
/// count, including those outside its bounds. Fetch caps come from the loader.
pub fn aggregate(
    date_interval: DateInterval,
    records: &[CompletedRecord],
    result_caps: ResultCaps,
    start_of_day: impl Fn(SystemTime) -> SystemTime,
) -> Dashboard {
    let mut records = records.to_vec();
    records.sort_by_key(|record| record.completed_at);

    let mut summary = Bucket::default();
    let mut days = BTreeMap::<_, Bucket>::new();
    for record in records {
        summary.record(record);
        days.entry(start_of_day(record.completed_at))
            .or_default()
            .record(record);
    }

    Dashboard {
        date_interval,
        summary: summary.metrics(),
        data_points: days
            .into_iter()
            .map(|(day_start, bucket)| DailyMetrics {
                day_start,
                metrics: bucket.metrics(),
            })
            .collect(),
        result_caps,
    }
}

#[derive(Default)]
struct Bucket {
    success_count: usize,
    failure_count: usize,
    total_duration_seconds: f64,
    duration_count: usize,
}

impl Bucket {
    fn record(&mut self, record: CompletedRecord) {
        if record.is_success {
            self.success_count += 1;
        } else {
            self.failure_count += 1;
        }

        if let Some(duration) = record.duration {
            self.total_duration_seconds += duration.as_secs_f64();
            self.duration_count += 1;
        }
    }

    fn metrics(self) -> Metrics {
        Metrics {
            success_count: self.success_count,
            failure_count: self.failure_count,
            average_duration_seconds: (self.duration_count > 0)
                .then(|| self.total_duration_seconds / self.duration_count as f64),
        }
    }
}
