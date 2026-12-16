import Foundation
import Security
import XCTest
@testable import GHOrchestratorCore

final class GitHubCredentialStoreTests: XCTestCase {
    func testSecurityPublicationReadsPasswordByUniquePersistentReference() throws {
        let identity = [kSecClass as String: kSecClassGenericPassword, kSecAttrAccount as String: "synthetic" as CFString]
        let reference = Data([1, 2, 3])
        let password = Data([4, 5, 6])
        var queries = 0
        let image = try SecurityKeychainDataStore.image(matching: identity) { query, output in
            let query = query as NSDictionary
            queries += 1
            XCTAssertEqual(query[kSecAttrAccount] as? String, "synthetic")
            if queries == 1 {
                XCTAssertEqual(query[kSecMatchLimit] as? String, kSecMatchLimitAll as String)
                XCTAssertEqual(query[kSecReturnPersistentRef] as? Bool, true)
                XCTAssertNil(query[kSecReturnData])
                output?.pointee = [reference] as CFArray
            } else {
                XCTAssertEqual(query[kSecMatchLimit] as? String, kSecMatchLimitOne as String)
                XCTAssertEqual(query[kSecMatchItemList] as? [Data], [reference])
                XCTAssertEqual(query[kSecReturnData] as? Bool, true)
                output?.pointee = password as CFData
            }
            return errSecSuccess
        }
        XCTAssertEqual(queries, 2)
        XCTAssertEqual(image, .init(reference: reference, data: password))
    }

    func testSecurityPublicationRejectsAmbiguousReferenceAndMakesOneMutation() throws {
        let identity = [kSecClass as String: kSecClassGenericPassword, kSecAttrAccount as String: "synthetic" as CFString]
        let reference = Data([1])
        var queries = 0
        XCTAssertThrowsError(try SecurityKeychainDataStore.image(matching: identity) { _, output in
            queries += 1
            output?.pointee = [reference, Data([2])] as CFArray
            return errSecSuccess
        }) { error in
            XCTAssertEqual(error as? GitHubCredentialStoreError, .publicationConflict)
        }
        XCTAssertEqual(queries, 1)

        let password = Data([3])
        var mutations = 0
        try SecurityKeychainDataStore.publish(password, replacing: reference, matching: identity, creating: identity, update: { query, attrs in
            XCTAssertEqual((query as NSDictionary)[kSecMatchItemList] as? [Data], [reference])
            XCTAssertEqual((attrs as NSDictionary)[kSecValueData] as? Data, password)
            mutations += 1
            return errSecSuccess
        }, add: { _, _ in
            XCTFail("Updating a known item must never add a replacement")
            return errSecParam
        })
        XCTAssertEqual(mutations, 1)

        try SecurityKeychainDataStore.publish(password, replacing: nil, matching: identity, creating: identity, update: { _, _ in
            XCTFail("Publication of an absent item must never update")
            return errSecParam
        }, add: { query, _ in
            XCTAssertEqual((query as NSDictionary)[kSecValueData] as? Data, password)
            XCTAssertNil((query as NSDictionary)[kSecMatchItemList])
            mutations += 1
            return errSecSuccess
        })
        XCTAssertEqual(mutations, 2)
    }

    func testInMemoryCredentialStoreRoundTripsAndDeletesSession() throws {
        let session = GitHubSession(
            accessToken: "access-token",
            tokenType: "bearer",
            scopes: ["repo"],
            username: "octocat"
        )
        let store = InMemoryCredentialStore()

        try store.saveSession(session)
        XCTAssertEqual(try store.loadSession(), session)

        try store.deleteSession()
        XCTAssertNil(try store.loadSession())
    }

    func testKeychainCredentialStoreRoundTripsThroughInjectedSeam() throws {
        let session = GitHubSession(
            accessToken: "access-token",
            tokenType: "bearer",
            scopes: ["repo", "workflow"],
            refreshToken: "refresh-token",
            username: "octocat"
        )
        let keychain = MockKeychainDataStore()
        let store = KeychainGitHubCredentialStore(
            keychain: keychain,
            service: "test.service",
            account: "test.account",
            encoder: JSONEncoder(),
            decoder: JSONDecoder()
        )

        try store.saveSession(session)

        XCTAssertEqual(keychain.lastWriteService, "test.service")
        XCTAssertEqual(keychain.lastWriteAccount, "test.account")
        XCTAssertEqual(try store.loadSession(), session)
    }

    func testKeychainCredentialStoreReturnsNilWhenSessionIsMissing() throws {
        let store = KeychainGitHubCredentialStore(
            keychain: MockKeychainDataStore(),
            service: "test.service",
            account: "test.account",
            encoder: JSONEncoder(),
            decoder: JSONDecoder()
        )

        XCTAssertNil(try store.loadSession())
    }

    func testPublicationPreservesLegacySessionAndRequiresTheOriginalItem() throws {
        let keychain = MockKeychainDataStore()
        let store = publicationTestStore(keychain)
        let prior = GitHubSession(accessToken: "prior", tokenType: "Bearer", username: "prior")
        let next = GitHubSession(accessToken: "next", tokenType: "Bearer", username: "next")
        let first = UUID()
        let second = UUID()
        let empty = try store.preparePublication(prior, receipt: first)
        XCTAssertNil(try store.loadSession())
        try store.publish(empty, authorizing: {})
        XCTAssertEqual(try store.loadSession(), prior)
        XCTAssertTrue(try store.provesPublication(first, session: prior))
        XCTAssertEqual(keychain.publications, 1)

        let retired = try store.preparePublication(next, receipt: second)
        keychain.reference = Data([2])
        XCTAssertThrowsError(try store.publish(retired, authorizing: { XCTFail("A replacement item cannot be admitted") }))
        XCTAssertEqual(keychain.publications, 1)

        let current = try store.preparePublication(next, receipt: second)
        XCTAssertThrowsError(try store.publish(current, authorizing: { throw CancellationError() }))
        XCTAssertTrue(try store.provesPublication(first, session: prior))
        try store.publish(current, authorizing: {})
        XCTAssertEqual(try store.loadSession(), next)
        XCTAssertTrue(try store.provesPublication(second, session: next))
        XCTAssertFalse(try store.provesPublication(first, session: next))
        XCTAssertFalse(try store.provesPublication(second, session: prior))
        XCTAssertEqual(keychain.publications, 2)
    }

    func testKeychainCredentialStoreThrowsDecodingErrorForCorruptData() {
        let keychain = MockKeychainDataStore()
        keychain.storedData = Data("not-json".utf8)
        let store = KeychainGitHubCredentialStore(
            keychain: keychain,
            service: "test.service",
            account: "test.account",
            encoder: JSONEncoder(),
            decoder: JSONDecoder()
        )

        XCTAssertThrowsError(try store.loadSession()) { error in
            guard case .decodingFailed(let message) = error as? GitHubCredentialStoreError else {
                return XCTFail("Expected decoding failure, got \(error)")
            }

            XCTAssertFalse(message.isEmpty)
        }
    }

    func testLegacyReaderSeesOnlyPublishedSessionBeforeAndAfterRestart() throws {
        let prior = publicationSession("prior")
        let candidate = publicationSession("candidate")

        for saved in [nil, prior] {
            let keychain = MockKeychainDataStore()
            let legacy = publicationTestStore(keychain)
            if let saved { try legacy.saveSession(saved) }

            let baseline = keychain.storedData
            let staged = ProposedPublication(baseline: baseline, session: candidate)
            XCTAssertEqual(try legacy.loadSession(), saved)
            XCTAssertEqual(keychain.storedData, baseline)
            XCTAssertEqual(try reopenedPublicationTestStore(keychain).loadSession(), saved)

            keychain.storedData = try staged.committedBytes()
            XCTAssertEqual(try reopenedPublicationTestStore(keychain).loadSession(), candidate)
        }
    }

    func testLostAcknowledgementRequiresExactSessionAndReceipt() throws {
        let keychain = MockKeychainDataStore()
        let candidate = publicationSession("candidate")
        let staged = ProposedPublication(baseline: nil, session: candidate)
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))
        XCTAssertThrowsError(try staged.publishLosingAcknowledgement(to: keychain)) { error in
            XCTAssertEqual(error as? ProposedPublication.FixtureError, .lostAcknowledgement)
        }
        XCTAssertTrue(try staged.isCurrentCommit(in: keychain))

        keychain.storedData = try ProposedPublication(baseline: nil, session: candidate).committedBytes()
        let legacy = publicationTestStore(keychain)
        XCTAssertEqual(try legacy.loadSession(), candidate)
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))

        keychain.storedData = try ProposedPublication(
            baseline: nil, session: publicationSession("replacement"), receipt: staged.receipt
        ).committedBytes()
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))

        try legacy.saveSession(candidate)
        XCTAssertEqual(try legacy.loadSession(), candidate)
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))
    }

    func testOldSaveAndDeleteBeforeAdmissionRetireChangedBaseline() throws {
        let keychain = MockKeychainDataStore()
        let oldApp = publicationTestStore(keychain)
        let candidate = publicationSession("candidate")
        let signedOut = ProposedPublication(baseline: nil, session: candidate)
        XCTAssertTrue(try signedOut.matchesBaseline(in: keychain))

        let prior = publicationSession("prior")
        try oldApp.saveSession(prior)
        XCTAssertFalse(try signedOut.matchesBaseline(in: keychain))
        let update = ProposedPublication(baseline: keychain.storedData, session: candidate)
        XCTAssertTrue(try update.matchesBaseline(in: keychain))

        try oldApp.saveSession(publicationSession("replacement"))
        XCTAssertFalse(try update.matchesBaseline(in: keychain))
        let afterReplacement = ProposedPublication(baseline: keychain.storedData, session: candidate)
        try oldApp.deleteSession()
        XCTAssertFalse(try afterReplacement.matchesBaseline(in: keychain))
        XCTAssertNil(try reopenedPublicationTestStore(keychain).loadSession())

        // A byte snapshot alone cannot report an intervening save and delete.
        XCTAssertTrue(try signedOut.matchesBaseline(in: keychain))
    }

    func testOldSaveAndSignOutAfterCommitRetireReceiptAcrossRestart() throws {
        let keychain = MockKeychainDataStore()
        let oldApp = publicationTestStore(keychain)
        let candidate = publicationSession("candidate")
        let staged = ProposedPublication(baseline: nil, session: candidate)
        let committed = try staged.committedBytes()
        keychain.storedData = committed
        XCTAssertTrue(try staged.isCurrentCommit(in: keychain))

        let next = ProposedPublication(baseline: committed, session: publicationSession("next"))
        try oldApp.saveSession(candidate)
        XCTAssertEqual(try reopenedPublicationTestStore(keychain).loadSession(), candidate)
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))
        XCTAssertFalse(try next.matchesBaseline(in: keychain))

        keychain.storedData = committed
        try oldApp.deleteSession()
        XCTAssertNil(try reopenedPublicationTestStore(keychain).loadSession())
        XCTAssertFalse(try staged.isCurrentCommit(in: keychain))
        XCTAssertFalse(try next.matchesBaseline(in: keychain))
    }

    private func publicationTestStore(_ keychain: MockKeychainDataStore) -> KeychainGitHubCredentialStore {
        KeychainGitHubCredentialStore(
            keychain: keychain,
            service: "synthetic.publication",
            account: "fixture-session",
            encoder: JSONEncoder(),
            decoder: JSONDecoder()
        )
    }

    private func reopenedPublicationTestStore(_ keychain: MockKeychainDataStore) -> KeychainGitHubCredentialStore {
        let reopenedKeychain = MockKeychainDataStore()
        reopenedKeychain.storedData = keychain.storedData
        return publicationTestStore(reopenedKeychain)
    }

    private func publicationSession(_ name: String) -> GitHubSession {
        GitHubSession(
            accessToken: "synthetic-access-\(name)",
            tokenType: "bearer",
            scopes: ["repo"],
            refreshToken: "synthetic-refresh-\(name)",
            accessTokenExpirationDate: Date(timeIntervalSinceReferenceDate: 900),
            refreshTokenExpirationDate: Date(timeIntervalSinceReferenceDate: 1_800),
            username: name
        )
    }
}

/// Models the proposed root JSON extension. The old reader/writer in the tests
/// uses the unchanged package implementation and sees only these injected bytes.
private struct ProposedPublication {
    enum FixtureError: Error {
        case invalidSessionObject
        case lostAcknowledgement
    }

    private struct Receipt: Decodable {
        let oauthPublicationReceipt: UUID?
    }

    let baseline: Data?
    let session: GitHubSession
    var receipt = UUID()

    func committedBytes() throws -> Data {
        let value = try JSONSerialization.jsonObject(with: JSONEncoder().encode(session))
        guard var fields = value as? [String: Any] else { throw FixtureError.invalidSessionObject }
        fields["oauthPublicationReceipt"] = receipt.uuidString
        return try JSONSerialization.data(withJSONObject: fields)
    }

    func matchesBaseline(in keychain: MockKeychainDataStore) throws -> Bool {
        try read(keychain) == baseline
    }

    func isCurrentCommit(in keychain: MockKeychainDataStore) throws -> Bool {
        guard let data = try read(keychain) else { return false }
        let decoder = JSONDecoder()
        guard try decoder.decode(Receipt.self, from: data).oauthPublicationReceipt == receipt else { return false }
        return try decoder.decode(GitHubSession.self, from: data) == session
    }

    func publishLosingAcknowledgement(to keychain: MockKeychainDataStore) throws {
        try keychain.writeData(committedBytes(), service: "synthetic.publication", account: "fixture-session")
        throw FixtureError.lostAcknowledgement
    }

    private func read(_ keychain: MockKeychainDataStore) throws -> Data? {
        try keychain.readData(service: "synthetic.publication", account: "fixture-session")
    }
}

private final class InMemoryCredentialStore: GitHubCredentialStore, @unchecked Sendable {
    private var session: GitHubSession?

    func loadSession() throws -> GitHubSession? {
        session
    }

    func saveSession(_ session: GitHubSession) throws {
        self.session = session
    }

    func deleteSession() throws {
        session = nil
    }
}

private final class MockKeychainDataStore: KeychainPublicationDataStore, @unchecked Sendable {
    var storedData: Data?
    var reference = Data([1])
    private(set) var publications = 0
    var lastWriteService: String?
    var lastWriteAccount: String?
    var lastDeleteService: String?
    var lastDeleteAccount: String?

    func readData(service: String, account: String) throws -> Data? {
        XCTAssertEqual(service, lastWriteService ?? service)
        XCTAssertEqual(account, lastWriteAccount ?? account)
        return storedData
    }

    func writeData(_ data: Data, service: String, account: String) throws {
        storedData = data
        lastWriteService = service
        lastWriteAccount = account
    }

    func deleteData(service: String, account: String) throws {
        storedData = nil
        lastDeleteService = service
        lastDeleteAccount = account
    }

    func image(service: String, account: String) throws -> KeychainPublicationImage? {
        try readData(service: service, account: account).map { KeychainPublicationImage(reference: reference, data: $0) }
    }

    func publish(_ data: Data, replacing reference: Data?, service: String, account: String) throws {
        guard reference == (storedData == nil ? nil : self.reference) else {
            throw GitHubCredentialStoreError.publicationConflict
        }
        try writeData(data, service: service, account: account)
        publications += 1
    }
}
