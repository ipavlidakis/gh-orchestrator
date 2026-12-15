#if OAUTH_KEYCHAIN_PROOF
import Foundation

protocol FixturePublicationStore: KeychainDataStore {
    func publish(_ data: Data, replacingExisting: Bool) throws
}

enum PublicationFailure: Error {
    case retired
    case changedBaseline
    case unprovenCommit
    case invalidSessionObject
    case lostAcknowledgement
}

/// This fixture has a single synchronous process owner. Staging never writes.
struct FixturePublication {
    struct Attempt: Equatable {
        let id = UUID()
        let baseline: Data?
    }

    private struct Stage {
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

    mutating func begin() throws -> Attempt {
        retire()
        let attempt = try Attempt(baseline: FixtureSlot.read(in: store))
        current = attempt
        return attempt
    }

    mutating func retire() {
        current = nil
        staged = nil
    }

    mutating func stage(_ session: GitHubSession, using attempt: Attempt) throws {
        guard current == attempt else { throw PublicationFailure.retired }
        staged = Stage(attempt: attempt, session: session)
    }

    mutating func commit(
        using attempt: Attempt,
        admitting admit: () throws -> Void,
        acknowledge: () throws -> Void = {}
    ) throws {
        guard let staged, staged.attempt == attempt else { throw PublicationFailure.retired }
        retire()
        let data = try encode(staged.session, receipt: attempt.id)
        guard try FixtureSlot.read(in: store) == attempt.baseline else {
            throw PublicationFailure.changedBaseline
        }
        try admit()
        do {
            try store.publish(data, replacingExisting: attempt.baseline != nil)
            try acknowledge()
        } catch {
            // A thrown write or acknowledgement does not authorize a retry.
            guard try proves(staged.session, receipt: attempt.id) else {
                throw PublicationFailure.unprovenCommit
            }
        }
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

    static func read(in store: any KeychainDataStore) throws -> Data? {
        try store.readData(service: service, account: account)
    }

    static func legacyStore(in store: any KeychainDataStore) -> KeychainGitHubCredentialStore {
        KeychainGitHubCredentialStore(
            keychain: store, service: service, account: account,
            encoder: JSONEncoder(), decoder: JSONDecoder()
        )
    }
}
#endif
