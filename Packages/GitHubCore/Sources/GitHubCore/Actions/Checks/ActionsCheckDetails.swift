import Foundation

/// A verified Actions run and optional job, scoped to a listed PR head and credential generation.
public struct ActionsCheckDetails: Sendable {
    public let runID: Int
    public let runAttempt: Int
    public let runStatus: String
    public let runConclusion: String?
    public let runURL: URL?
    public let jobID: Int?
    public let jobAttempt: Int?
    public let jobStatus: String?
    public let jobConclusion: String?
    public let jobURL: URL?
    /// Repository write access as reported by GitHub at the time of this read.
    public let viewerCanRetry: Bool
    /// The run's age or number of attempts has reached a published GitHub retry limit.
    public let retryLimitReached: Bool

    /// Indicates whether the workflow outcome supports retrying failed jobs.
    public var isFailedRun: Bool { runStatus == "completed" && runConclusion == "failure" }

    /// Indicates whether the selected job has finished and can have a log.
    public var canReadJobLog: Bool { jobID != nil && jobStatus == "completed" }

    let revision: DashboardPullRequestRevision
}
