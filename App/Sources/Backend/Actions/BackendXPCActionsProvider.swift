import Foundation
import GitHubCoreModels

/// Shares one diagnostics implementation between dashboard and viewer revisions.
struct BackendXPCActionsProvider<Revision: Sendable>: ActionsCheckProviding {
    let read: @Sendable (BackendXPCActionsRead) async throws -> BackendXPCActionsReadResult
    let write: @Sendable (BackendXPCActionsWrite) async throws -> BackendXPCActionsWriteResult
    let origin: @Sendable (Revision) async throws -> BackendXPCActionsOrigin

    func loadActionsCheckDetails(for revision: Revision, target: ActionsCheckTarget) async throws -> ActionsCheckDetails {
        let operation = try await BackendXPCActionsRead.details(origin(revision), target: target)
        let result = try await read(operation)
        guard operation.accepts(result), case .details(let selection, let presentation) = result,
              let repository = GitHubRepository(owner: selection.address.owner, name: selection.address.repository),
              let address = PullRequestAddress(repository: repository, number: selection.address.number) else {
            throw BackendXPCFailure.invalidMessage
        }
        return ActionsCheckDetails(
            presentation: presentation, independentReference: .init(id: selection.id, address: address)
        )
    }

    func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        let operation = BackendXPCActionsRead.jobLog(try selection(for: details))
        let result = try await read(operation)
        guard operation.accepts(result), case .jobLog(let log) = result else { throw BackendXPCFailure.invalidMessage }
        return log
    }

    func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        let selection = try selection(for: details)
        let command = UUID()
        do {
            _ = try await write(.rerunFailedJobs(selection, command: command))
        } catch BackendXPCFailure.uncertain {
            if case .retryConfirmed(true)? = try? await read(.confirmRetry(selection, command: command)) { return }
            try Task.checkCancellation()
            throw ActionsCheckError.retryUnconfirmed
        }
    }

    private func selection(for details: ActionsCheckDetails) throws -> BackendXPCActionsSelection {
        guard let reference = details.independentReference else { throw BackendXPCFailure.expiredReference }
        let address = reference.address
        return BackendXPCActionsSelection(
            id: reference.id,
            address: BackendXPCAddress(owner: address.repository.owner, repository: address.repository.name, number: address.number)
        )
    }
}
