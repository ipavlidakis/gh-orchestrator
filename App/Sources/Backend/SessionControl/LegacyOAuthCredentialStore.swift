#if RUST_BACKEND_RUNTIME
import Foundation
import struct GHOrchestratorCore.GitHubSession
import struct GHOrchestratorCore.KeychainGitHubCredentialStore
import Synchronization

/// Shares the legacy credential with the rollback backend and retains the pending OAuth publication in memory.
final class LegacyOAuthCredentialStore: AppProvisionalOAuthCredentialStore {
    private struct Stage: Sendable {
        let authorization: UUID
        let publication: KeychainGitHubCredentialStore.Publication
    }

    private let store: KeychainGitHubCredentialStore
    private let staged = Mutex<Stage?>(nil)

    init(_ store: KeychainGitHubCredentialStore) {
        self.store = store
    }

    func loadSession() throws -> GitHubSession? { try store.loadSession() }

    func saveSession(_ session: GitHubSession) throws {
        try staged.withLock { pending in
            pending = nil
            try store.saveSession(session)
        }
    }

    func deleteSession() throws {
        try staged.withLock { pending in
            pending = nil
            try store.deleteSession()
        }
    }

    func stage(_ session: GitHubSession, authorization: UUID) throws {
        try staged.withLock { pending in
            pending = nil
            pending = Stage(authorization: authorization, publication: try store.preparePublication(session, receipt: authorization))
        }
    }

    func promote(_ authorization: UUID, authorizing authorize: () throws -> Void) throws {
        try staged.withLock { pending in
            guard let stage = pending, stage.authorization == authorization else { throw CancellationError() }
            pending = nil
            try store.publish(stage.publication, authorizing: authorize)
        }
    }

    func didCommit(_ authorization: UUID, session: GitHubSession) throws -> Bool {
        try store.provesPublication(authorization, session: session)
    }

    func discardStage(authorization: UUID?) {
        staged.withLock { pending in
            if authorization == nil || pending?.authorization == authorization { pending = nil }
        }
    }
}
#endif
