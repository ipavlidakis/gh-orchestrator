import Foundation


/// A verified Actions run and optional job, scoped to a listed PR head and credential generation.
public struct ActionsCheckDetails: Sendable {
    /// Bounded metadata supplied by the exact Actions job read.
    public struct JobSummary: Codable, Equatable, Sendable {
        public let name: String?
        public let startedAt: Date?
        public let completedAt: Date?
        public let failedStep: String?

        public init(name: String?, startedAt: Date?, completedAt: Date?, failedStep: String?) {
            self.name = name
            self.startedAt = startedAt
            self.completedAt = completedAt
            self.failedStep = failedStep
        }
    }

    /// Display metadata for a run and optional job. It carries no GitHub client authorization.
    public struct Presentation: Codable, Equatable, Sendable {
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
        public let jobSummary: JobSummary?
        /// Repository write access as reported by GitHub at the time of this read.
        public let viewerCanRetry: Bool
        /// The run's age or number of attempts has reached a published GitHub retry limit.
        public let retryLimitReached: Bool

        /// Copies the display fields verified by an independent backend.
        public init(
            runID: Int, runAttempt: Int, runStatus: String, runConclusion: String?, runURL: URL?,
            jobID: Int?, jobAttempt: Int?, jobStatus: String?, jobConclusion: String?, jobURL: URL?,
            viewerCanRetry: Bool, retryLimitReached: Bool, jobSummary: JobSummary? = nil
        ) {
            self.runID = runID
            self.runAttempt = runAttempt
            self.runStatus = runStatus
            self.runConclusion = runConclusion
            self.runURL = runURL
            self.jobID = jobID
            self.jobAttempt = jobAttempt
            self.jobStatus = jobStatus
            self.jobConclusion = jobConclusion
            self.jobURL = jobURL
            self.jobSummary = jobSummary
            self.viewerCanRetry = viewerCanRetry
            self.retryLimitReached = retryLimitReached
        }
    }

    /// The issuing backend's opaque identifier and PR address for an independent selection.
    public struct IndependentReference: Sendable {
        public let id: UUID
        public let address: PullRequestAddress

        /// Creates a reference for follow-up calls to the independent backend that issued it.
        public init(id: UUID, address: PullRequestAddress) {
            self.id = id
            self.address = address
        }
    }

    public let presentation: Presentation
    public let independentReference: IndependentReference?
    package let revision: DashboardPullRequestRevision?

    /// Projects an independent backend's verified details for display.
    ///
    /// Pass this value back to its issuing backend for log and retry operations. It cannot
    /// authorize operations on a local ``GitHubClient``.
    public init(presentation: Presentation, independentReference: IndependentReference) {
        self.presentation = presentation
        self.independentReference = independentReference
        revision = nil
    }

    package init(presentation: Presentation, revision: DashboardPullRequestRevision) {
        self.presentation = presentation
        self.revision = revision
        independentReference = nil
    }

    public var runID: Int { presentation.runID }
    public var runAttempt: Int { presentation.runAttempt }
    public var runStatus: String { presentation.runStatus }
    public var runConclusion: String? { presentation.runConclusion }
    public var runURL: URL? { presentation.runURL }
    public var jobID: Int? { presentation.jobID }
    public var jobAttempt: Int? { presentation.jobAttempt }
    public var jobStatus: String? { presentation.jobStatus }
    public var jobConclusion: String? { presentation.jobConclusion }
    public var jobURL: URL? { presentation.jobURL }
    public var viewerCanRetry: Bool { presentation.viewerCanRetry }
    public var retryLimitReached: Bool { presentation.retryLimitReached }

    /// Indicates whether the workflow outcome supports retrying failed jobs.
    public var isFailedRun: Bool { runStatus == "completed" && runConclusion == "failure" }

    /// Indicates whether the selected job has finished and can have a log.
    public var canReadJobLog: Bool { jobID != nil && jobStatus == "completed" }
}
