use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gh_rust_github_core::settings_insights::{
    CompletedRecord, DailyMetrics, DateInterval, Metrics, ResultCaps, aggregate,
};

fn instant(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn utc_day_start(time: SystemTime) -> SystemTime {
    let seconds = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
    instant(seconds - seconds % 86_400)
}

fn april_rolling_period() -> DateInterval {
    DateInterval {
        start: instant(1_773_662_400), // 2026-03-16 12:00 UTC
        end: instant(1_776_254_400),   // 2026-04-15 12:00 UTC
    }
}

#[test]
fn workflow_fixture_keeps_local_day_starts_and_elapsed_durations() {
    // The two completed runs from the Swift ActionsInsightsTests fixture in UTC+14.
    let april_1 = instant(1_775_037_600); // 10:00 UTC, midnight the next day locally
    let april_2 = instant(1_775_124_000);
    let records = [
        CompletedRecord::new(
            april_2 + Duration::from_secs(4_800),
            Some(april_2 + Duration::from_secs(3_600)),
            false,
        ),
        CompletedRecord::new(april_1 + Duration::from_secs(600), Some(april_1), true),
    ];
    let offset = Duration::from_secs(14 * 3_600);
    let dashboard = aggregate(
        april_rolling_period(),
        &records,
        ResultCaps::default(),
        |time| utc_day_start(time + offset) - offset,
    );

    assert_eq!(dashboard.date_interval, april_rolling_period());
    assert_eq!(dashboard.summary.total_count(), 2);
    assert_eq!(dashboard.summary.success_rate(), Some(0.5));
    assert_eq!(dashboard.summary.failure_rate(), Some(0.5));
    assert_eq!(dashboard.summary.average_duration_seconds, Some(900.0));
    assert_eq!(
        dashboard.data_points,
        [
            DailyMetrics {
                day_start: april_1,
                metrics: Metrics {
                    success_count: 1,
                    failure_count: 0,
                    average_duration_seconds: Some(600.0),
                },
            },
            DailyMetrics {
                day_start: april_2,
                metrics: Metrics {
                    success_count: 0,
                    failure_count: 1,
                    average_duration_seconds: Some(1_200.0),
                },
            },
        ]
    );
}

#[test]
fn selected_job_fixture_averages_job_durations() {
    // The selected Build jobs from the Swift fixture have their own start/end timestamps.
    let april_1 = instant(1_775_001_600);
    let april_2 = instant(1_775_088_000);
    let records = [
        CompletedRecord::new(
            april_1 + Duration::from_secs(36_420),
            Some(april_1 + Duration::from_secs(36_120)),
            true,
        ),
        CompletedRecord::new(
            april_2 + Duration::from_secs(40_980),
            Some(april_2 + Duration::from_secs(39_780)),
            false,
        ),
    ];
    let dashboard = aggregate(
        april_rolling_period(),
        &records,
        ResultCaps::default(),
        utc_day_start,
    );

    assert_eq!(dashboard.summary.total_count(), 2);
    assert_eq!(dashboard.summary.average_duration_seconds, Some(750.0));
    assert_eq!(dashboard.data_points[0].day_start, april_1);
    assert_eq!(
        dashboard.data_points[0].metrics.average_duration_seconds,
        Some(300.0)
    );
    assert_eq!(dashboard.data_points[1].day_start, april_2);
    assert_eq!(
        dashboard.data_points[1].metrics.average_duration_seconds,
        Some(1_200.0)
    );
}

#[test]
fn completion_buckets_preserve_creation_period_bounds_and_late_completions() {
    let interval = DateInterval {
        start: instant(1_772_323_200), // 2026-03-01 00:00 UTC
        end: instant(1_775_001_600),   // 2026-04-01 00:00 UTC
    };
    let just_before_end = interval.end - Duration::from_millis(1);
    let just_after_end = interval.end + Duration::from_millis(1);
    let records = [
        CompletedRecord::new(just_after_end, None, false),
        CompletedRecord::new(interval.start, None, true),
        CompletedRecord::new(just_before_end, None, true),
        CompletedRecord::new(interval.end, None, true),
    ];
    let dashboard = aggregate(interval, &records, ResultCaps::default(), utc_day_start);

    assert_eq!(dashboard.date_interval, interval);
    assert_eq!(dashboard.summary.total_count(), 4);
    assert_eq!(dashboard.summary.success_rate(), Some(0.75));
    assert_eq!(dashboard.summary.failure_rate(), Some(0.25));
    assert_eq!(dashboard.summary.average_duration_seconds, None);
    assert_eq!(dashboard.data_points.len(), 3); // Empty reporting days remain absent.
    assert_eq!(dashboard.data_points[0].day_start, interval.start);
    assert_eq!(
        dashboard.data_points[1].day_start,
        utc_day_start(just_before_end)
    );
    assert_eq!(dashboard.data_points[2].day_start, interval.end);
    let end_day = dashboard.data_points[2].metrics;
    assert_eq!(end_day.total_count(), 2);
    assert_eq!(end_day.success_rate(), Some(0.5));
    assert_eq!(end_day.failure_rate(), Some(0.5));
}

#[test]
fn calendar_days_can_be_shorter_than_24_hours() {
    // The supplied calendar boundaries for 2026-03-08/09 in New York straddle spring DST.
    let march_8 = instant(1_772_946_000); // 05:00 UTC
    let march_9 = instant(1_773_028_800); // 04:00 UTC
    let interval = DateInterval {
        start: march_8,
        end: march_9 + Duration::from_secs(86_400),
    };
    let records = [
        CompletedRecord::new(march_9, None, false),
        CompletedRecord::new(march_9 - Duration::from_millis(1), None, true),
        CompletedRecord::new(march_8, None, true),
    ];
    let dashboard = aggregate(interval, &records, ResultCaps::default(), |time| {
        if time < march_9 { march_8 } else { march_9 }
    });

    assert_eq!(dashboard.data_points.len(), 2);
    assert_eq!(dashboard.data_points[0].day_start, march_8);
    assert_eq!(dashboard.data_points[0].metrics.success_count, 2);
    assert_eq!(dashboard.data_points[1].day_start, march_9);
    assert_eq!(dashboard.data_points[1].metrics.failure_count, 1);
}

#[test]
fn missing_or_reversed_timing_keeps_counts_and_uses_only_known_durations() {
    let interval = april_rolling_period();
    let end = instant(1_775_124_000);
    let next_day = end + Duration::from_secs(86_400);
    let records = [
        CompletedRecord::new(end, None, true),
        CompletedRecord::new(end, Some(end + Duration::from_secs(1)), false),
        CompletedRecord::new(end, Some(end), false),
        CompletedRecord::new(end, Some(end - Duration::from_millis(2_500)), true),
        CompletedRecord::new(next_day, Some(next_day - Duration::from_secs(8)), false),
        CompletedRecord::new(next_day + Duration::from_secs(86_400), None, false),
    ];
    let dashboard = aggregate(interval, &records, ResultCaps::default(), utc_day_start);

    assert_eq!(dashboard.summary.total_count(), 6);
    assert_eq!(dashboard.summary.success_rate(), Some(1.0 / 3.0));
    assert_eq!(dashboard.summary.failure_rate(), Some(2.0 / 3.0));
    assert_eq!(dashboard.summary.average_duration_seconds, Some(3.5));
    let daily_averages: Vec<_> = dashboard
        .data_points
        .iter()
        .map(|point| point.metrics.average_duration_seconds)
        .collect();
    assert_eq!(daily_averages, [Some(1.25), Some(8.0), None]);
    assert_eq!(dashboard.result_caps, ResultCaps::default());
}

#[test]
fn caps_are_independent_of_each_other_and_of_contributing_record_count() {
    let interval = april_rolling_period();
    let record = CompletedRecord::new(interval.end, None, false);
    for (workflow_runs, jobs) in [(false, false), (true, false), (false, true), (true, true)] {
        let caps = ResultCaps {
            workflow_runs,
            jobs,
        };
        let partial = aggregate(interval, &[record], caps, utc_day_start);
        assert_eq!(partial.result_caps, caps);
        assert_eq!(partial.summary.total_count(), 1);

        let empty = aggregate(interval, &[], caps, |_| {
            panic!("empty input has no buckets")
        });
        assert_eq!(empty.result_caps, caps);
        assert_eq!(empty.summary.total_count(), 0);
        assert_eq!(empty.summary.success_rate(), None);
        assert_eq!(empty.summary.failure_rate(), None);
        assert_eq!(empty.summary.average_duration_seconds, None);
        assert!(empty.data_points.is_empty());
    }
}
