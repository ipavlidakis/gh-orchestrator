/// The checks and workflow jobs loaded for one expanded pull request.
public struct DashboardCheckDetails: Codable, Equatable, Sendable {
    /// Actions runs and their paginated job and step details.
    public let workflowRuns: [WorkflowRunItem]
    /// Check runs and commit statuses outside the listed Actions runs.
    public let externalChecks: [ExternalCheckItem]

    /// Coverage confirmed by the producer, when available.
    public let isComplete: Bool?

    /// Creates the expanded checks displayed for a single verified pull request revision.
    public init(workflowRuns: [WorkflowRunItem], externalChecks: [ExternalCheckItem], isComplete: Bool? = nil) {
        self.workflowRuns = workflowRuns
        self.externalChecks = externalChecks
        self.isComplete = isComplete
    }
}
