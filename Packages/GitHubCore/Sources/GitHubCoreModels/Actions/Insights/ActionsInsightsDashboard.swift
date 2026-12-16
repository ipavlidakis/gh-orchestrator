import Foundation

/// The aggregate and daily metrics for a workflow or one of its jobs.
public struct ActionsInsightsDashboard: Equatable, Sendable {
    /// The requested reporting interval.
    public let dateInterval: DateInterval
    /// The metrics across all included records.
    public let summary: ActionsInsightsSummary
    /// Daily metrics in chronological order. Days with no included records are omitted.
    public let dataPoints: [ActionsInsightsDataPoint]
    /// Whether GitHub reported more workflow runs than the service fetched.
    public let isWorkflowRunResultCapped: Bool
    /// Whether GitHub reported more jobs than the service fetched for any included run.
    public let isJobResultCapped: Bool

    /// Creates a dashboard for an interval with optional fetch-limit indicators.
    public init(
        dateInterval: DateInterval,
        summary: ActionsInsightsSummary,
        dataPoints: [ActionsInsightsDataPoint],
        isWorkflowRunResultCapped: Bool = false,
        isJobResultCapped: Bool = false
    ) {
        self.dateInterval = dateInterval
        self.summary = summary
        self.dataPoints = dataPoints
        self.isWorkflowRunResultCapped = isWorkflowRunResultCapped
        self.isJobResultCapped = isJobResultCapped
    }
}
