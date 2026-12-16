import Foundation
import GitHubCoreModels

/// Preserves the existing dashboard data source and Actions panel contracts.
struct BackendXPCDashboardDetails: DashboardDetailLoading, ActionsCheckProviding {
    let read: @Sendable (BackendXPCDashboardRead) async throws -> BackendXPCDashboardReadResult
    let write: @Sendable (BackendXPCDashboardWrite) async throws -> BackendXPCDashboardWriteResult
    let resolve: @Sendable (DashboardRevisionReference) async throws -> BackendXPCReference
    let actions: BackendXPCActionsProvider<DashboardRevisionReference>

    func loadDashboardChecks(
        for reference: DashboardRevisionReference,
        verdict: CheckRollupState,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardCheckDetails {
        let wireReference = try await resolve(reference)
        guard case .checks(let details) = try await read(.checks(wireReference, verdict: verdict, limits: .init(queryLimits))) else {
            throw BackendXPCFailure.invalidMessage
        }
        return details
    }

    func loadDashboardReviewComments(
        for reference: DashboardRevisionReference, queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardReviewComments {
        let wireReference = try await resolve(reference)
        guard case .reviewComments(let comments) = try await read(.reviewComments(wireReference, limits: .init(queryLimits))) else {
            throw BackendXPCFailure.invalidMessage
        }
        return comments
    }

    func rerunDashboardWorkflowJob(for reference: DashboardRevisionReference, runID: Int, jobID: Int) async throws {
        let wireReference = try await resolve(reference)
        let command = UUID()
        do {
            _ = try await write(.rerunJob(wireReference, runID: runID, jobID: jobID, command: command))
        } catch BackendXPCFailure.uncertain {
            if case .retryConfirmed(true)? = try? await read(.confirmRetry(
                wireReference, runID: runID, jobID: jobID, command: command
            )) { return }
            try Task.checkCancellation()
            throw ActionsCheckError.retryUnconfirmed
        }
    }

    func loadActionsCheckDetails(
        for revision: DashboardRevisionReference, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        try await actions.loadActionsCheckDetails(for: revision, target: target)
    }

    func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        try await actions.loadActionsJobLog(for: details)
    }

    func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        try await actions.rerunFailedActionsJobs(for: details)
    }
}
