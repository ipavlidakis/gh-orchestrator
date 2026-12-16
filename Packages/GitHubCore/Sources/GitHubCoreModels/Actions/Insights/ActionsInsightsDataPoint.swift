import Foundation

/// The metrics for records that completed on the same calendar day.
public struct ActionsInsightsDataPoint: Equatable, Identifiable, Sendable {
    /// The start of the calendar day, which identifies this point.
    public var id: Date { date }

    /// The start of the day in the reporting calendar.
    public let date: Date
    /// The number of included records with a success conclusion.
    public let successCount: Int
    /// The number of included records with any other conclusion.
    public let failureCount: Int
    /// The mean known duration in seconds, or nil when no duration is available.
    public let averageDurationSeconds: TimeInterval?

    /// Creates a daily metrics point using the supplied calendar day boundary.
    public init(
        date: Date,
        successCount: Int,
        failureCount: Int,
        averageDurationSeconds: TimeInterval?
    ) {
        self.date = date
        self.successCount = successCount
        self.failureCount = failureCount
        self.averageDurationSeconds = averageDurationSeconds
    }

    /// The sum of the success and failure counts.
    public var totalCount: Int {
        successCount + failureCount
    }

    /// The fraction of included records that succeeded, or nil when the count is zero.
    public var successRate: Double? {
        guard totalCount > 0 else {
            return nil
        }

        return Double(successCount) / Double(totalCount)
    }

    /// The fraction of included records that failed, or nil when the count is zero.
    public var failureRate: Double? {
        guard totalCount > 0 else {
            return nil
        }

        return Double(failureCount) / Double(totalCount)
    }
}
