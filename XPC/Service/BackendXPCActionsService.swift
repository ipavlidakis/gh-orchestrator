import Foundation
import GitHubCore

actor BackendXPCActionsService {
    typealias ResolveDashboard = @Sendable (BackendXPCReference, BackendXPCGeneration) async throws -> DashboardRevisionReference
    typealias ResolveViewer = @Sendable (BackendXPCReference, BackendXPCGeneration) async throws -> DashboardPullRequestRevision

    private struct Entry {
        let origin: BackendXPCActionsOrigin
        let details: ActionsCheckDetails
    }

    private struct RetryScope: Equatable, Sendable {
        let generation: BackendXPCGeneration
        let selection: BackendXPCActionsSelection
    }

    private let client: GitHubClient
    private let resolveDashboard: ResolveDashboard
    private let resolveViewer: ResolveViewer
    private let receipts = BackendXPCActionsRetryReceipts<RetryScope>()
    private var selections: [UUID: Entry] = [:]
    private var order: [UUID] = []
    private let selectionCapacity = 256

    init(client: GitHubClient, resolveDashboard: @escaping ResolveDashboard, resolveViewer: @escaping ResolveViewer) {
        self.client = client
        self.resolveDashboard = resolveDashboard
        self.resolveViewer = resolveViewer
    }

    func read(_ operation: BackendXPCActionsRead, generation: BackendXPCGeneration) async throws -> BackendXPCActionsReadResult {
        do {
            switch operation {
            case .details(let origin, let target):
                let reference = origin.reference
                guard reference.generation == generation else { throw BackendXPCFailure.staleGeneration }
                let details: ActionsCheckDetails
                switch origin {
                case .dashboard:
                    guard case .dashboard = reference.scope else { throw BackendXPCFailure.expiredReference }
                    let revision = try await resolveDashboard(reference, generation)
                    details = try await client.loadActionsCheckDetails(for: revision, target: target)
                case .viewer:
                    guard reference.scope == .pullRequest(reference.address) else { throw BackendXPCFailure.expiredReference }
                    let revision = try await resolveViewer(reference, generation)
                    details = try await client.loadActionsCheckDetails(for: revision, target: target)
                }
                try Task.checkCancellation()
                let id = UUID()
                selections[id] = Entry(origin: origin, details: details)
                order.append(id)
                if order.count > selectionCapacity {
                    selections.removeValue(forKey: order.removeFirst())
                }
                return .details(.init(id: id, address: reference.address), details.presentation)
            case .jobLog(let selection):
                let details = try await details(for: selection, generation: generation)
                return .jobLog(try await client.loadActionsJobLog(for: details))
            case .confirmRetry(let selection, let command):
                let details = try await details(for: selection, generation: generation)
                let scope = RetryScope(generation: generation, selection: selection)
                let accepted = try await receipts.reconcile(command, scope: scope) { [client] in
                    try await client.checkActionsRetryRun(for: details)
                }
                return .retryConfirmed(accepted)
            }
        } catch {
            throw failure(for: error)
        }
    }

    func write(_ operation: BackendXPCActionsWrite, generation: BackendXPCGeneration) async throws -> BackendXPCActionsWriteResult {
        let selection: BackendXPCActionsSelection
        let command: UUID
        switch operation {
        case .rerunFailedJobs(let requested, let requestedCommand):
            selection = requested
            command = requestedCommand
        }
        do {
            let details = try await details(for: selection, generation: generation)
            try await receipts.begin(command, scope: RetryScope(generation: generation, selection: selection))
            do {
                try await client.rerunFailedActionsJobs(for: details)
                await receipts.finish(command, accepted: true)
            } catch {
                await receipts.finish(command, accepted: false)
                throw error
            }
            return .rerunAccepted
        } catch ActionsCheckError.retryUnconfirmed {
            throw BackendXPCFailure.uncertain(command: command)
        } catch {
            throw failure(for: error)
        }
    }

    private func details(for selection: BackendXPCActionsSelection, generation: BackendXPCGeneration) async throws -> ActionsCheckDetails {
        guard let entry = selections[selection.id], selection.address == entry.origin.reference.address else {
            throw BackendXPCFailure.expiredReference
        }
        let reference = entry.origin.reference
        guard reference.generation == generation else { throw BackendXPCFailure.staleGeneration }
        switch entry.origin {
        case .dashboard: _ = try await resolveDashboard(reference, generation)
        case .viewer: _ = try await resolveViewer(reference, generation)
        }
        return entry.details
    }

    func retireAccount(_ account: UUID) async {
        removeSelections { $0.account == account }
        await receipts.retire { $0.generation.account == account }
    }

    func retireConfiguration(_ generation: BackendXPCGeneration) async {
        removeSelections { $0 == generation }
        await receipts.retire { $0.generation == generation }
    }

    private func removeSelections(where matches: (BackendXPCGeneration) -> Bool) {
        order.removeAll { id in
            guard let entry = selections[id], matches(entry.origin.reference.generation) else { return false }
            selections.removeValue(forKey: id)
            return true
        }
    }

    private func failure(for error: any Error) -> any Error {
        if let failure = error as? BackendXPCFailure { return failure }
        if error is CancellationError { return BackendXPCFailure.cancelled }
        if let failure = error as? ActionsCheckError { return BackendXPCActionsFailure.diagnostics(failure) }
        if let failure = error as? DashboardDetailError { return BackendXPCDashboardFailure.detail(failure) }
        if let failure = error as? GitHubAPIClientError {
            if let wire = BackendXPCGitHubFailure.shared(failure) { return wire }
            if case .requestFailed(let status, _) = failure { return BackendXPCActionsFailure.requestStatus(status) }
        }
        return BackendXPCActionsFailure.unavailable
    }
}
