import Foundation
import GitHubCore

struct BackendXPCDashboardService: Sendable {
    private struct RetryScope: Equatable, Sendable {
        let reference: BackendXPCReference
        let runID: Int
        let jobID: Int
    }

    private let client: GitHubClient
    private let resolve: BackendXPCActionsService.ResolveDashboard
    private let receipts = BackendXPCActionsRetryReceipts<RetryScope>()

    init(client: GitHubClient, resolve: @escaping BackendXPCActionsService.ResolveDashboard) {
        self.client = client
        self.resolve = resolve
    }

    func read(_ operation: BackendXPCDashboardRead, generation: BackendXPCGeneration) async throws -> BackendXPCDashboardReadResult {
        do {
            let revision = try await revision(for: operation.reference, generation: generation)
            switch operation {
            case .checks(_, let verdict, let limits):
                return .checks(try await client.loadDashboardChecks(for: revision, verdict: verdict, queryLimits: limits.domain))
            case .reviewComments(_, let limits):
                return .reviewComments(try await client.loadDashboardReviewComments(for: revision, queryLimits: limits.domain))
            case .confirmRetry(let reference, let runID, let jobID, let command):
                let scope = RetryScope(reference: reference, runID: runID, jobID: jobID)
                let accepted = try await receipts.reconcile(command, scope: scope) {
                    try await client.checkActionsRetryRun(for: revision, runID: runID)
                }
                return .retryConfirmed(accepted)
            }
        } catch {
            throw failure(for: error)
        }
    }

    func write(_ operation: BackendXPCDashboardWrite, generation: BackendXPCGeneration) async throws -> BackendXPCDashboardWriteResult {
        switch operation {
        case .rerunJob(let reference, let runID, let jobID, let command):
            do {
                let revision = try await revision(for: reference, generation: generation)
                let scope = RetryScope(reference: reference, runID: runID, jobID: jobID)
                try await receipts.begin(command, scope: scope)
                do {
                    try await client.rerunDashboardWorkflowJob(for: revision, runID: runID, jobID: jobID)
                    await receipts.finish(command, accepted: true)
                } catch {
                    await receipts.finish(command, accepted: false)
                    throw error
                }
                return .rerunAccepted
            } catch {
                throw failure(for: error, retry: command)
            }
        }
    }

    private func revision(for reference: BackendXPCReference, generation: BackendXPCGeneration) async throws -> DashboardRevisionReference {
        guard case .dashboard = reference.scope else { throw BackendXPCFailure.expiredReference }
        guard reference.generation == generation else { throw BackendXPCFailure.staleGeneration }
        return try await resolve(reference, generation)
    }

    func retireAccount(_ account: UUID) async {
        await receipts.retire { $0.reference.generation.account == account }
    }

    func retireConfiguration(_ generation: BackendXPCGeneration) async {
        await receipts.retire { $0.reference.generation == generation }
    }

    private func failure(for error: any Error, retry command: UUID? = nil) -> any Error {
        if let failure = error as? BackendXPCFailure { return failure }
        if error is CancellationError { return BackendXPCFailure.cancelled }
        if let failure = error as? DashboardDetailError { return BackendXPCDashboardFailure.detail(failure) }
        if let failure = error as? ActionsCheckError { return BackendXPCActionsFailure.diagnostics(failure) }
        if case ActionsJobRetryError.rerunFailed(_, _, _, let underlying) = error, let command {
            if let underlying {
                if let wire = BackendXPCGitHubFailure.shared(underlying) { return wire }
                switch underlying {
                case .requestFailed(let status, _) where status < 500:
                    return BackendXPCDashboardFailure.jobRetryStatus(status)
                default: break
                }
            }
            return BackendXPCFailure.uncertain(command: command)
        }
        if let jobs = error as? ActionsJobsEnrichmentError {
            switch jobs {
            case .workflowJobsRequestFailed(_, let runID, _, let underlying):
                if let underlying {
                    if let wire = BackendXPCGitHubFailure.shared(underlying) { return wire }
                    if case .requestFailed(let status, _) = underlying {
                        return BackendXPCDashboardFailure.workflowJobs(runID: runID, status: status)
                    }
                }
                return BackendXPCDashboardFailure.workflowJobs(runID: runID, status: nil)
            case .invalidWorkflowJobsResponse(_, let runID, _):
                return BackendXPCDashboardFailure.workflowJobs(runID: runID, status: nil)
            }
        }
        if let failure = error as? GitHubAPIClientError {
            if let wire = BackendXPCGitHubFailure.shared(failure) { return wire }
            if case .requestFailed(let status, _) = failure { return BackendXPCDashboardFailure.requestStatus(status) }
        }
        return BackendXPCDashboardFailure.unavailable
    }
}
