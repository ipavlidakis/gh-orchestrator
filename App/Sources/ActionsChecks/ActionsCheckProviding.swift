import GitHubCore

protocol ActionsCheckProviding: Sendable {
    var actionsCheckClient: GitHubClient { get }
}

extension ActionsCheckProviding {
    func actionsDetails(
        for revision: DashboardPullRequestRevision, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        try await actionsCheckClient.loadActionsCheckDetails(for: revision, target: target)
    }

    func actionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        try await actionsCheckClient.loadActionsJobLog(for: details)
    }

    func retryFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        try await actionsCheckClient.rerunFailedActionsJobs(for: details)
    }
}
