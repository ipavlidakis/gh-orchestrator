#if OAUTH_KEYCHAIN_PROOF
import Darwin
import Foundation
import Security

@main
struct OAuthKeychainProof {
    private enum Phase: String {
        case model, holdOwner, probeOwner
        case setup, holdEmpty, inspectEmpty, publishEmpty, legacyResave, inspectPlain
        case holdPrior, publishPrior, legacySignOut
    }

    static func main() {
        do {
            try run()
        } catch ProofFailure.ownerBusy {
            print("REJECT owner busy before Keychain access")
            exit(73)
        } catch ProofFailure.operation(let operation, let status) {
            print("FAIL \(operation) OSStatus=\(status)")
            exit(EXIT_FAILURE)
        } catch ProofFailure.unexpectedResult(let scenario) {
            print("FAIL \(scenario)")
            exit(EXIT_FAILURE)
        } catch GitHubCredentialStoreError.keychainFailure(let operation, let status) {
            print("FAIL production \(operation) OSStatus=\(status)")
            exit(EXIT_FAILURE)
        } catch {
            print("FAIL fixture rejected or incomplete")
            exit(EXIT_FAILURE)
        }
    }

    private static func run() throws {
        let env = ProcessInfo.processInfo.environment
        guard CommandLine.arguments.count == 3, let phase = Phase(rawValue: CommandLine.arguments[1]),
              let scratch = env["AGENT_TMP_DIR"], let artifacts = env["AGENT_ARTIFACTS_ROOT"]
        else { throw ProofFailure.usage }
        let owner = try FixtureOwner(directory: CommandLine.arguments[2], scratch: scratch, artifacts: artifacts)
        try withExtendedLifetime(owner) {
            switch phase {
            case .model:
                try model()
            case .holdOwner:
                hold()
            case .probeOwner:
                break
            default:
                guard env["GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL"] == "approved",
                      let password = env["GH_OAUTH_KEYCHAIN_PROOF_PASSWORD"],
                      UUID(uuidString: password) != nil
                else { throw ProofFailure.usage }
                try runPhysical(phase, owner: owner, password: password)
            }
        }
        print("PASS \(phase.rawValue)")
    }

    private static func runPhysical(_ phase: Phase, owner: FixtureOwner, password: String) throws {
        umask(0o077)
        try ScopedKeychain.requireSuccess(SecKeychainSetUserInteractionAllowed(false), "disable-interaction")
        let create = phase == .setup
        let primary = try ScopedKeychain(in: owner, slot: .primary, password: password, create: create)
        let decoy = try ScopedKeychain(in: owner, slot: .decoy, password: password, create: create)
        if create { try legacyStore(in: decoy).saveSession(session("decoy")) }
        let decoyImage = try FixtureSlot.read(in: decoy)
        try verifyLegacy(session("decoy"), in: decoy)

        let first = session("first")
        let second = session("second")
        let legacy = legacyStore(in: primary)
        switch phase {
        case .setup, .inspectEmpty:
            try verifyLegacy(nil, in: primary)
        case .holdEmpty, .holdPrior:
            let prior = phase == .holdEmpty ? nil : first
            var publication = FixturePublication(store: primary)
            let attempt = try publication.begin()
            try publication.stage(second, using: attempt)
            try verifyLegacy(prior, in: primary)
            hold()
        case .publishEmpty:
            try verifySecurityPublication(first, in: primary)
            try publish(first, after: first, in: primary)
        case .legacyResave:
            try verifyLegacy(first, in: primary)
            try expect(try FixturePublication(store: primary).currentReceipt() != nil, "pre-resave receipt")
            try legacy.saveSession(first)
            try verifyPlain(first, in: primary)
        case .inspectPlain:
            try verifyPlain(first, in: primary)
        case .publishPrior:
            try verifySecurityPublication(second, in: primary)
        case .legacySignOut:
            try verifyLegacy(second, in: primary)
            try expect(try FixturePublication(store: primary).currentReceipt() != nil, "pre-sign-out receipt")
            try legacy.deleteSession()
            try verifyLegacy(nil, in: primary)
        default:
            throw ProofFailure.usage
        }
        try expect(try FixtureSlot.read(in: decoy) == decoyImage, "decoy bytes")
    }

    private static func model() throws {
        let store = ModelStore()
        let first = session("first")
        let second = session("second")
        try publish(first, after: nil, in: store)
        let legacy = legacyStore(in: store)
        try legacy.saveSession(first)
        try verifyPlain(first, in: store)

        var old = FixturePublication(store: store)
        let abandoned = try old.begin()
        try old.stage(second, using: abandoned)
        var restarted = FixturePublication(store: store)
        do {
            try restarted.commit(using: abandoned.id, admitting: {})
            throw ProofFailure.unexpectedResult("restarted stage")
        } catch PublicationFailure.retired {}

        try publish(second, after: first, in: store)
        try legacy.deleteSession()
        try verifyLegacy(nil, in: store)
    }

    private static func verifySecurityPublication(_ next: GitHubSession, in store: ScopedKeychain) throws {
        let legacy = legacyStore(in: store)
        let baseline = try store.image(service: FixtureSlot.service, account: FixtureSlot.account)
        let receipt = UUID()
        let publication = try legacy.preparePublication(next, receipt: receipt)
        do {
            try legacy.publish(publication, authorizing: { throw CancellationError() })
            throw ProofFailure.unexpectedResult("production authorization fence")
        } catch is CancellationError {}
        try expect(try store.image(service: FixtureSlot.service, account: FixtureSlot.account) == baseline,
                   "production cancellation preserved baseline")
        try legacy.publish(publication, authorizing: {})
        try expect(try legacy.provesPublication(receipt, session: next), "production receipt and session")
        try expect(try !legacy.provesPublication(UUID(), session: next), "production wrong receipt")
        try verifyLegacy(next, in: store)
        if let baseline {
            try expect(try store.image(service: FixtureSlot.service, account: FixtureSlot.account)?.reference == baseline.reference,
                       "production update retained original item")
        }
    }

    private static func publish(
        _ next: GitHubSession, after prior: GitHubSession?, in store: any FixturePublicationStore & KeychainDataStore
    ) throws {
        var publication = FixturePublication(store: store)
        let rejected = try publication.begin()
        try publication.stage(next, using: rejected)
        try verifyLegacy(prior, in: store)
        do {
            try publication.commit(using: rejected.id, admitting: { throw CancellationError() })
            throw ProofFailure.unexpectedResult("loss before admission")
        } catch is CancellationError {}
        try expect(try FixtureSlot.read(in: store) == rejected.baseline, "baseline after rejected admission")

        let accepted = try publication.begin()
        try publication.stage(next, using: accepted)
        do {
            try publication.commit(using: accepted.id, admitting: {}) {
                throw PublicationFailure.lostAcknowledgement
            }
            throw ProofFailure.unexpectedResult("lost acknowledgement after write")
        } catch PublicationFailure.lostAcknowledgement {
            try expect(try publication.proves(next, receipt: accepted.id), "exact committed receipt and session")
        }
        try expect(try !publication.proves(next, receipt: rejected.id), "different receipt")
        try expect(try !publication.proves(session("other"), receipt: accepted.id), "different session")
        try verifyLegacy(next, in: store)
    }

    private static func legacyStore(in store: any FixturePublicationStore & KeychainDataStore) -> KeychainGitHubCredentialStore {
        KeychainGitHubCredentialStore(
            keychain: store, service: FixtureSlot.service, account: FixtureSlot.account,
            encoder: JSONEncoder(), decoder: JSONDecoder()
        )
    }

    private static func verifyLegacy(_ expected: GitHubSession?, in store: any FixturePublicationStore & KeychainDataStore) throws {
        try expect(try legacyStore(in: store).loadSession() == expected, "legacy session")
    }

    private static func verifyPlain(_ expected: GitHubSession, in store: any FixturePublicationStore & KeychainDataStore) throws {
        try verifyLegacy(expected, in: store)
        try expect(try FixturePublication(store: store).currentReceipt() == nil, "legacy receipt removed")
    }

    private static func expect(_ result: Bool, _ scenario: String) throws {
        guard result else { throw ProofFailure.unexpectedResult(scenario) }
    }

    private static func hold() {
        FileHandle.standardOutput.write(Data("READY\n".utf8))
        _ = readLine()
    }

    private static func session(_ label: String) -> GitHubSession {
        GitHubSession(
            accessToken: "synthetic-access-\(label)", tokenType: "Bearer", scopes: ["repo"],
            refreshToken: "synthetic-refresh-\(label)",
            accessTokenExpirationDate: Date(timeIntervalSinceReferenceDate: 900),
            refreshTokenExpirationDate: Date(timeIntervalSinceReferenceDate: 1_800), username: label
        )
    }
}

private final class ModelStore: FixturePublicationStore, KeychainDataStore, @unchecked Sendable {
    // The standalone model runs all phases on one thread.
    private var data: Data?

    func readData(service: String, account: String) throws -> Data? { data }
    func writeData(_ data: Data, service: String, account: String) throws { self.data = data }
    func deleteData(service: String, account: String) throws { data = nil }

    func publish(_ data: Data, replacingExisting: Bool) throws {
        guard replacingExisting == (self.data != nil) else { throw PublicationFailure.changedBaseline }
        self.data = data
    }
}
#endif
