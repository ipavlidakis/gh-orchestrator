import GitHubCore

protocol ActionsCheckProviding<Revision>: Sendable {
    associatedtype Revision: Sendable
    var actionsCheckClient: GitHubClient { get }
    func actionsDetails(for revision: Revision, target: ActionsCheckTarget) async throws -> ActionsCheckDetails
}

extension ActionsCheckProviding where Revision == DashboardPullRequestRevision {
    func actionsDetails(
        for revision: DashboardPullRequestRevision, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        try await actionsCheckClient.loadActionsCheckDetails(for: revision, target: target)
    }
}

extension ActionsCheckProviding {
    func actionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        try await actionsCheckClient.loadActionsJobLog(for: details)
    }

    func retryFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        try await actionsCheckClient.rerunFailedActionsJobs(for: details)
    }
}
