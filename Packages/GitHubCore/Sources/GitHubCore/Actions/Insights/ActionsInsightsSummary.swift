import Foundation

/// Success, failure, and duration metrics across the records included in an insights result.
public struct ActionsInsightsSummary: Equatable, Sendable {
    /// The number of included completed records.
    public let totalCount: Int
    /// The number of included records with a success conclusion.
    public let successCount: Int
    /// The number of included records with any other conclusion.
    public let failureCount: Int
    /// The mean known duration in seconds, or nil when no duration is available.
    public let averageDurationSeconds: TimeInterval?

    /// Creates a summary with an optional average duration in seconds.
    public init(
        totalCount: Int,
        successCount: Int,
        failureCount: Int,
        averageDurationSeconds: TimeInterval?
    ) {
        self.totalCount = totalCount
        self.successCount = successCount
        self.failureCount = failureCount
        self.averageDurationSeconds = averageDurationSeconds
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
