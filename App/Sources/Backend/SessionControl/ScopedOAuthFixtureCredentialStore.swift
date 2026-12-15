#if RUST_BACKEND_FIXTURE_APP
import Foundation
import struct GHOrchestratorCore.GitHubSession
import Synchronization

/// Adapts the task-only Keychain to the broker's existing promotion entry point.
final class ScopedOAuthFixtureCredentialStore: AppProvisionalOAuthCredentialStore {
    enum Fault: Equatable, Sendable {
        case none, losePeerBeforeAdmission, rejectWrite, loseAcknowledgement, unreadableOutcome
    }

    private let store: any FixturePublicationStore
    private let publication: Mutex<FixturePublication>
    private let fault: Fault
    private let beforeAdmission: @Sendable () -> Void

    init(
        store: any FixturePublicationStore,
        fault: Fault = .none,
        beforeAdmission: @escaping @Sendable () -> Void = {}
    ) {
        self.store = store
        publication = Mutex(FixturePublication(store: store))
        self.fault = fault
        self.beforeAdmission = beforeAdmission
    }

    func loadSession() throws -> GitHubSession? {
        guard let data = try FixtureSlot.read(in: store) else { return nil }
        return try JSONDecoder().decode(GitHubSession.self, from: data)
    }

    func saveSession(_ session: GitHubSession) throws {
        try publication.withLock { state in
            state.retire()
            try store.writeData(JSONEncoder().encode(session), service: FixtureSlot.service, account: FixtureSlot.account)
        }
    }

    func deleteSession() throws {
        try publication.withLock { state in
            state.retire()
            try store.deleteData(service: FixtureSlot.service, account: FixtureSlot.account)
        }
    }

    func stage(_ session: GitHubSession, authorization: UUID) throws {
        try publication.withLock { state in
            let attempt = try state.begin(id: authorization)
            try state.stage(session, using: attempt)
        }
    }

    func promote(_ authorization: UUID, authorizing authorize: () throws -> Void) throws {
        try publication.withLock {
            try $0.commit(using: authorization, admitting: {
                if fault == .losePeerBeforeAdmission { beforeAdmission() }
                try authorize()
                if fault == .rejectWrite { throw ProofFailure.unexpectedResult("fixture write rejected") }
            }, acknowledge: {
                if fault == .loseAcknowledgement || fault == .unreadableOutcome {
                    throw PublicationFailure.lostAcknowledgement
                }
            })
        }
    }

    func didCommit(_ authorization: UUID, session: GitHubSession) throws -> Bool {
        if fault == .unreadableOutcome {
            throw ProofFailure.unexpectedResult("fixture outcome unreadable")
        }
        return try publication.withLock { try $0.proves(session, receipt: authorization) }
    }

    func discardStage(authorization: UUID?) {
        publication.withLock { $0.retire(authorization) }
    }
}
#endif
