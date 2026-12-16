/// The checks and workflow jobs loaded for one expanded pull request.
public struct DashboardCheckDetails: Codable, Equatable, Sendable {
    /// Actions runs and their paginated job and step details.
    public let workflowRuns: [WorkflowRunItem]
    /// Check runs and commit statuses outside the listed Actions runs.
    public let externalChecks: [ExternalCheckItem]

    /// Creates the expanded checks displayed for a single verified pull request revision.
    public init(workflowRuns: [WorkflowRunItem], externalChecks: [ExternalCheckItem]) {
        self.workflowRuns = workflowRuns
        self.externalChecks = externalChecks
    }
}
