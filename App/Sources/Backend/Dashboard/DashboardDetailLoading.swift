import GitHubCoreModels

/// Resolves dashboard details and commands using the references issued by the listing service.
protocol DashboardDetailLoading: Sendable {
    func loadDashboardChecks(
        for reference: DashboardRevisionReference, verdict: CheckRollupState, queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardCheckDetails

    func loadDashboardReviewComments(
        for reference: DashboardRevisionReference, queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardReviewComments

    func rerunDashboardWorkflowJob(for reference: DashboardRevisionReference, runID: Int, jobID: Int) async throws
}

#if !RUST_ONLY_BACKEND
import GitHubCore

extension GitHubClient: DashboardDetailLoading, ActionsCheckProviding {
    typealias Revision = DashboardRevisionReference
}
#endif
