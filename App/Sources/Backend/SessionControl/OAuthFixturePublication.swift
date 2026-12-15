#if OAUTH_KEYCHAIN_PROOF || RUST_BACKEND_FIXTURE_APP
import Foundation
#if RUST_BACKEND_FIXTURE_APP
import struct GHOrchestratorCore.GitHubSession
#endif

protocol FixturePublicationStore: Sendable {
    func readData(service: String, account: String) throws -> Data?
    func writeData(_ data: Data, service: String, account: String) throws
    func deleteData(service: String, account: String) throws
    func publish(_ data: Data, replacingExisting: Bool) throws
}

enum PublicationFailure: Error {
    case retired
    case changedBaseline
    case invalidSessionObject
    case lostAcknowledgement
}

/// This fixture has a single synchronous process owner. Staging never writes.
struct FixturePublication: Sendable {
    struct Attempt: Equatable, Sendable {
        let id: UUID
        let baseline: Data?
    }

    private struct Stage: Sendable {
        let attempt: Attempt
        let session: GitHubSession
    }

    private struct Receipt: Decodable {
        let oauthPublicationReceipt: UUID?
    }

    private let store: any FixturePublicationStore
    private var current: Attempt?
    private var staged: Stage?

    init(store: any FixturePublicationStore) {
        self.store = store
    }

    mutating func begin(id: UUID = UUID()) throws -> Attempt {
        retire()
        let attempt = try Attempt(id: id, baseline: FixtureSlot.read(in: store))
        current = attempt
        return attempt
    }

    mutating func retire(_ id: UUID? = nil) {
        guard id == nil || current?.id == id else { return }
        current = nil
        staged = nil
    }

    mutating func stage(_ session: GitHubSession, using attempt: Attempt) throws {
        guard current == attempt else { throw PublicationFailure.retired }
        staged = Stage(attempt: attempt, session: session)
    }

    mutating func commit(
        using id: UUID,
        admitting admit: () throws -> Void,
        acknowledge: () throws -> Void = {}
    ) throws {
        guard let staged, staged.attempt.id == id else { throw PublicationFailure.retired }
        retire()
        let data = try encode(staged.session, receipt: id)
        guard try FixtureSlot.read(in: store) == staged.attempt.baseline else {
            throw PublicationFailure.changedBaseline
        }
        try admit()
        try store.publish(data, replacingExisting: staged.attempt.baseline != nil)
        try acknowledge()
    }

    func proves(_ session: GitHubSession, receipt: UUID) throws -> Bool {
        guard let data = try FixtureSlot.read(in: store) else { return false }
        let decoder = JSONDecoder()
        guard try decoder.decode(Receipt.self, from: data).oauthPublicationReceipt == receipt else { return false }
        return try decoder.decode(GitHubSession.self, from: data) == session
    }

    func currentReceipt() throws -> UUID? {
        guard let data = try FixtureSlot.read(in: store) else { return nil }
        return try JSONDecoder().decode(Receipt.self, from: data).oauthPublicationReceipt
    }

    private func encode(_ session: GitHubSession, receipt: UUID) throws -> Data {
        let encoded = try JSONEncoder().encode(session)
        guard var fields = try JSONSerialization.jsonObject(with: encoded) as? [String: Any] else {
            throw PublicationFailure.invalidSessionObject
        }
        fields["oauthPublicationReceipt"] = receipt.uuidString
        return try JSONSerialization.data(withJSONObject: fields)
    }
}

enum FixtureSlot {
    static let service = "GHOrchestrator.synthetic-oauth-publication"
    static let account = "synthetic-session"

    static func read(in store: any FixturePublicationStore) throws -> Data? {
        try store.readData(service: service, account: account)
    }
}
#endif
