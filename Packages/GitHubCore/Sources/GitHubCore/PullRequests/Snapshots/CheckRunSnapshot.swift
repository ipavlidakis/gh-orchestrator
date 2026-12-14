import Foundation

/// A check run reported for a pull request, optionally linked to a workflow run.
public struct CheckRunSnapshot: Equatable, Sendable {
    public let name: String
    public let status: String
    public let conclusion: String?
    public let detailsURL: URL?
    public let completedAt: Date?
    public let appName: String?
    public let appSlug: String?
    public let workflowRun: WorkflowRunReferenceSnapshot?

    /// Creates a snapshot of a check run with its available result and provenance.
    public init(
        name: String,
        status: String,
        conclusion: String? = nil,
        detailsURL: URL? = nil,
        completedAt: Date? = nil,
        appName: String? = nil,
        appSlug: String? = nil,
        workflowRun: WorkflowRunReferenceSnapshot? = nil
    ) {
        self.name = name
        self.status = status
        self.conclusion = conclusion
        self.detailsURL = detailsURL
        self.completedAt = completedAt
        self.appName = appName
        self.appSlug = appSlug
        self.workflowRun = workflowRun
    }
}
