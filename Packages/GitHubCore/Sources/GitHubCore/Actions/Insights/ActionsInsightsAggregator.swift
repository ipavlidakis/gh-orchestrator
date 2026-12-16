import GitHubCoreModels
import Foundation

struct ActionsInsightsAggregator {
    func dashboard(
        dateInterval: DateInterval,
        calendar: Calendar,
        records: [ActionsInsightsRecord],
        workflowRunCapped: Bool,
        jobCapped: Bool
    ) -> ActionsInsightsDashboard {
        let sortedRecords = records.sorted { $0.completedAt < $1.completedAt }
        let summary = summary(records: sortedRecords)
        let points = dataPoints(records: sortedRecords, calendar: calendar)

        return ActionsInsightsDashboard(
            dateInterval: dateInterval,
            summary: summary,
            dataPoints: points,
            isWorkflowRunResultCapped: workflowRunCapped,
            isJobResultCapped: jobCapped
        )
    }

    private func summary(records: [ActionsInsightsRecord]) -> ActionsInsightsSummary {
        let successCount = records.filter(\.isSuccess).count
        let failureCount = records.count - successCount
        let durations = records.compactMap(\.durationSeconds)
        let averageDuration = durations.isEmpty ? nil : durations.reduce(0, +) / Double(durations.count)

        return ActionsInsightsSummary(
            totalCount: records.count,
            successCount: successCount,
            failureCount: failureCount,
            averageDurationSeconds: averageDuration
        )
    }

    private func dataPoints(records: [ActionsInsightsRecord], calendar: Calendar) -> [ActionsInsightsDataPoint] {
        var buckets: [Date: Bucket] = [:]

        for record in records {
            let day = calendar.startOfDay(for: record.completedAt)
            var bucket = buckets[day] ?? Bucket()
            bucket.record(record)
            buckets[day] = bucket
        }

        return buckets.keys.sorted().map { day in
            let bucket = buckets[day] ?? Bucket()
            return ActionsInsightsDataPoint(
                date: day,
                successCount: bucket.successCount,
                failureCount: bucket.failureCount,
                averageDurationSeconds: bucket.averageDurationSeconds
            )
        }
    }

    private struct Bucket {
        var successCount = 0
        var failureCount = 0
        var totalDurationSeconds: TimeInterval = 0
        var durationCount = 0

        mutating func record(_ record: ActionsInsightsRecord) {
            if record.isSuccess {
                successCount += 1
            } else {
                failureCount += 1
            }

            if let durationSeconds = record.durationSeconds {
                totalDurationSeconds += durationSeconds
                durationCount += 1
            }
        }

        var averageDurationSeconds: TimeInterval? {
            guard durationCount > 0 else {
                return nil
            }

            return totalDurationSeconds / Double(durationCount)
        }
    }
}
