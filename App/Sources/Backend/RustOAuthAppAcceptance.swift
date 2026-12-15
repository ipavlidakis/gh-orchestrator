#if RUST_BACKEND_FIXTURE_APP
import Darwin
import Foundation
import struct GHOrchestratorCore.GitHubSession
import struct GHOrchestratorCore.OAuthAppConfiguration
import protocol GitHubCore.GitHubHTTPTransport
import Security
import Synchronization

/// Explicit roles in the signed fixture executable, before ordinary app startup.
@MainActor
enum RustOAuthAppAcceptance {
    private final class PreAuthCapture: Sendable {
        let value = Mutex<(UUID, BackendXPCMachConnection)?>(nil)
    }

    private enum Role: String {
        case setup, seedPrior, hold, signedOut, rollback
        case authorizeAbsent, replacePrior, losePeer, rejectWrite, unreadableOutcome

        var fault: ScopedOAuthFixtureCredentialStore.Fault {
            switch self {
            case .losePeer: .losePeerBeforeAdmission
            case .rejectWrite: .rejectWrite
            case .unreadableOutcome: .unreadableOutcome
            case .replacePrior: .loseAcknowledgement
            default: .none
            }
        }
    }

    static func run(_ arguments: [String]) async throws {
        let env = ProcessInfo.processInfo.environment
        guard arguments.count == 3, let role = Role(rawValue: arguments[0]),
              env["GH_OAUTH_KEYCHAIN_PROOF_PHYSICAL"] == "approved",
              let password = env["GH_OAUTH_KEYCHAIN_PROOF_PASSWORD"], UUID(uuidString: password) != nil,
              let scratch = env["AGENT_TMP_DIR"], let artifacts = env["AGENT_ARTIFACTS_ROOT"],
              let endpoint = URL(string: arguments[2]), XPCSessionMaterial.rustFixturePort(endpoint) != nil
        else { throw ProofFailure.usage }
        let owner = try FixtureOwner(directory: arguments[1], scratch: scratch, artifacts: artifacts)
        defer { withExtendedLifetime(owner) {} }
        umask(0o077)
        try ScopedKeychain.requireSuccess(SecKeychainSetUserInteractionAllowed(false), "disable-interaction")
        let create = role == .setup
        let primary = try ScopedKeychain(in: owner, slot: .primary, password: password, create: create)
        let decoy = try ScopedKeychain(in: owner, slot: .decoy, password: password, create: create)
        let decoyStore = ScopedOAuthFixtureCredentialStore(store: decoy)
        let sentinel = syntheticSession("decoy")
        if create { try decoyStore.saveSession(sentinel) }
        let decoyImage = try FixtureSlot.read(in: decoy)
        try expect(try decoyStore.loadSession() == sentinel, "same-label decoy")

        let preAuth = PreAuthCapture()
        let store = ScopedOAuthFixtureCredentialStore(store: primary, fault: role.fault) {
            preAuth.value.withLock { $0?.1.invalidate() }
        }
        switch role {
        case .setup:
            try expect(try store.loadSession() == nil, "empty primary beside decoy")
        case .seedPrior:
            try expect(try store.loadSession() == nil, "empty primary before prior seed")
            try store.saveSession(syntheticSession("prior"))
        case .hold:
            FileHandle.standardOutput.write(Data("READY\n".utf8))
            _ = readLine()
        case .rollback, .signedOut:
            try await restoreSwift(store: store, endpoint: endpoint, signedOut: role == .signedOut)
        default:
            try await authorize(role, endpoint: endpoint, store: store, preAuth: preAuth)
        }
        try expect(try FixtureSlot.read(in: decoy) == decoyImage, "decoy bytes")
        print("PASS \(role.rawValue)")
    }

    private static func authorize(
        _ role: Role, endpoint: URL, store: ScopedOAuthFixtureCredentialStore,
        preAuth: PreAuthCapture
    ) async throws {
        guard let identity = XPCPeerIdentity() else { throw ProofFailure.unexpectedResult("fixture signing identity") }
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let connection = XPCBackendConnection(peer: identity, broker: broker)
        let initialGeneration = await broker.accountGeneration
        let prior = try store.loadSession()
        try expect((role == .authorizeAbsent) == (prior == nil), "authorization arm baseline")
        let priorConnection: UUID?
        do {
            if let prior {
                try expect(prior == syntheticSession("prior"), "expected prior account")
                let old = try await connection.oauthFixtureStatus()
                try verifyStatus(old, generation: initialGeneration)
                try await retire(old, connection: connection, broker: broker, identity: identity)
                priorConnection = old.receipt.connectionID
            } else {
                try await expectFailure(.signedOut) { _ = try await connection.oauthFixtureStatus() }
                priorConnection = nil
            }

            let client = BackendXPCClient(requiredCapabilities: [.rustOAuthFixture]) { id, onLoss in
                let channel = makeChannel(identity, onLoss: onLoss)
                preAuth.value.withLock { $0 = (id, channel) }
                return channel
            }
            try await exchange(role, client: client, broker: broker, endpoint: endpoint, prior: prior, store: store)
            let capture = preAuth.value.withLock { $0 }
            guard let capture, !capture.1.isCurrent else {
                throw ProofFailure.unexpectedResult("pre-auth connection retired")
            }
            if role == .authorizeAbsent || role == .replacePrior {
                let generation = await broker.accountGeneration
                try expect(generation != initialGeneration, "durable commit has fresh generation")
                let witness = try await connection.oauthFixtureStatus()
                try verifyStatus(witness, generation: generation)
                try expect(witness.channel !== capture.1 && witness.receipt.connectionID != capture.0
                           && witness.receipt.connectionID != priorConnection,
                           "install uses fresh verified connection")
                await connection.disconnect()
                let reconnected = try await connection.oauthFixtureStatus()
                try verifyStatus(reconnected, generation: generation)
                try expect(reconnected.channel !== witness.channel && reconnected.receipt.connectionID != witness.receipt.connectionID
                           && !witness.channel.isCurrent,
                           "reconnect uses fresh verified connection")
                try await retire(reconnected, connection: connection, broker: broker, identity: identity)
            } else if role == .unreadableOutcome {
                try await expectSessionUnavailable(broker)
            } else {
                // A failed attempt can still leave the prior account eligible on a fresh generation.
                // Readback above proves that the failed candidate did not replace it.
                try expect(try store.loadSession() == prior, "failed candidate did not replace prior session")
            }
        } catch {
            await connection.disconnect()
            await broker.shutdown()
            throw error
        }
        await connection.disconnect()
        await broker.shutdown()
    }

    private static func exchange(
        _ role: Role, client: BackendXPCClient, broker: XPCSessionBroker, endpoint: URL,
        prior: GitHubSession?, store: ScopedOAuthFixtureCredentialStore
    ) async throws {
        var promptMatches = false
        do {
            try await RustOAuthFixtureAuthorization(client: client, broker: broker).authorize(
                at: endpoint, onVerifiedPeer: verifyHelper
            ) { code, url in
                promptMatches = code == "TEST-OAUTH" && url == endpoint.appending(path: "activate")
            }
        } catch is CancellationError where role == .losePeer {
            try expect(promptMatches && store.loadSession() == prior, "peer loss retained prior session")
            return
        } catch ProofFailure.unexpectedResult("fixture write rejected") where role == .rejectWrite {
            try expect(promptMatches && store.loadSession() == prior, "write rejection retained prior session")
            return
        } catch XPCSessionControlError.persistenceRecoveryFailed where role == .unreadableOutcome {
            try expect(promptMatches, "unreadable outcome followed a verified prompt")
            return
        }
        try expect(role == .authorizeAbsent || role == .replacePrior, "failed arm unexpectedly committed")
        try expect(promptMatches && store.loadSession()?.username == "signed-oauth-fixture", "validated account persisted")
    }

    private typealias Witness = (status: BackendXPCSubscription, receipt: XPCSessionBroker.Receipt, channel: BackendXPCMachConnection)

    private static func retire(
        _ old: Witness, connection: XPCBackendConnection, broker: XPCSessionBroker, identity: XPCPeerIdentity
    ) async throws {
        await connection.disconnect()
        try expect(!old.channel.isCurrent, "prior physical connection retired")
        do {
            try await broker.checkCurrent(old.receipt)
            throw ProofFailure.unexpectedResult("prior receipt remained eligible")
        } catch is CancellationError {}

        // A signed retirement acknowledgement also fences the helper side, which
        // may receive its physical-loss notification after the app sees it.
        let cleanup = BackendXPCClient { _, onLoss in makeChannel(identity, onLoss: onLoss) }
        do {
            let result = try await cleanup.send(.retireAccount(old.receipt.accountGeneration))
            try expect(result == .acknowledged, "prior helper retirement")
        } catch {
            await cleanup.shutdown()
            throw error
        }
        await cleanup.shutdown()
    }

    private static func verifyStatus(_ witness: Witness, generation: UUID) throws {
        guard witness.receipt.accountGeneration == generation, witness.status.checkpoint.generation.account == generation,
              case .snapshot(let event) = witness.status.delivery, case .snapshot(.status(.idle)) = event.update,
              event.cursor == witness.status.checkpoint, witness.channel.isCurrent
        else { throw ProofFailure.unexpectedResult("authenticated status witness") }
        try verifyHelper(witness.channel)
    }

    private static func verifyHelper(_ channel: BackendXPCMachConnection) throws {
        let pid = channel.physicalConnection.processIdentifier
        let helper = Bundle.main.bundleURL
            .appending(path: "Contents/XPCServices/GHOrchestratorXPC.xpc/Contents/MacOS/GHOrchestratorXPC")
        var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN) * 4)
        guard pid > 0, proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 else {
            throw ProofFailure.unexpectedResult("task helper PID")
        }
        let processPath = String(decoding: buffer.prefix { $0 != 0 }.map(UInt8.init(bitPattern:)), as: UTF8.self)
        try expect(URL(fileURLWithPath: processPath).resolvingSymlinksInPath() == helper.resolvingSymlinksInPath(),
                   "verified task helper executable")
    }

    nonisolated private static func makeChannel(
        _ identity: XPCPeerIdentity, onLoss: @escaping @Sendable () -> Void
    ) -> BackendXPCMachConnection {
        BackendXPCMachConnection(
            connection: NSXPCConnection(serviceName: identity.identifier),
            requirement: identity.requirement,
            interface: NSXPCInterface(with: BackendXPCServiceWire.self),
            onLoss: onLoss
        )
    }

    private static func expectFailure(_ expected: BackendXPCFailure, _ operation: () async throws -> Void) async throws {
        do {
            try await operation()
            throw ProofFailure.unexpectedResult("expected XPC failure")
        } catch let error as BackendXPCFailure where error == expected {}
    }

    private static func expectSessionUnavailable(_ broker: XPCSessionBroker) async throws {
        do {
            _ = try await broker.beginConnection()
            throw ProofFailure.unexpectedResult("unreadable outcome allowed provisioning")
        } catch XPCSessionControlError.unavailable {}
    }

    private static func restoreSwift(store: ScopedOAuthFixtureCredentialStore, endpoint: URL, signedOut: Bool) async throws {
        let saved = try store.loadSession()
        let transport = OAuthFixtureRollbackTransport(endpoint: endpoint, saved: saved)
        let config = OAuthAppConfiguration(
            clientID: "rust-oauth-fixture", authorizeURL: endpoint.appending(path: "activate"),
            deviceCodeURL: endpoint.appending(path: "login/device/code"),
            accessTokenURL: endpoint.appending(path: "login/oauth/access_token")
        )
        let backend = SwiftGitHubBackend(configuration: .configured(config), credentialStore: store,
                                        transport: transport, apiBaseURL: endpoint, graphQLURL: endpoint.appending(path: "graphql"))
        if signedOut {
            guard case .signedOut = backend.authentication, saved == nil else {
                throw ProofFailure.unexpectedResult("signed-out reopen")
            }
            return
        }
        guard case .authenticated(let username) = backend.authentication, username == "signed-oauth-fixture", saved?.username == username else {
            throw ProofFailure.unexpectedResult("Swift did not restore account")
        }
        let user = try await backend.client.authenticatedUser()
        try expect(user.login == username, "exact saved token accepted by loopback")
        backend.signOut()
        let deadline = ContinuousClock.now.advanced(by: .seconds(3))
        while ContinuousClock.now < deadline {
            if case .signedOut = backend.authentication {
                try expect(try store.loadSession() == nil, "Swift sign-out durable deletion")
                return
            }
            if case .failed = backend.authentication { break }
            try await Task.sleep(for: .milliseconds(20))
        }
        throw ProofFailure.unexpectedResult("Swift sign-out did not complete")
    }

    private static func expect(_ accepted: Bool, _ scenario: String) throws {
        guard accepted else { throw ProofFailure.unexpectedResult(scenario) }
    }

    private static func syntheticSession(_ name: String) -> GitHubSession {
        .init(accessToken: "synthetic-\(name)", tokenType: "Bearer", scopes: ["repo"], username: name)
    }
}

private final class OAuthFixtureRollbackTransport: GitHubHTTPTransport {
    private final class NoRedirect: NSObject, URLSessionTaskDelegate {
        func urlSession(
            _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
        ) { completionHandler(nil) }
    }

    private let userURL: URL
    private let authorization: String?
    private let session: URLSession

    init(endpoint: URL, saved: GitHubSession?) {
        userURL = endpoint.appending(path: "user")
        authorization = saved.flatMap {
            $0.tokenType.caseInsensitiveCompare("bearer") == .orderedSame ? "Bearer \($0.accessToken)" : nil
        }
        let configuration = URLSessionConfiguration.ephemeral
        configuration.connectionProxyDictionary = [:]
        configuration.timeoutIntervalForRequest = 5
        session = URLSession(configuration: configuration, delegate: NoRedirect(), delegateQueue: nil)
    }

    deinit { session.invalidateAndCancel() }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        guard request.url == userURL, request.httpMethod == "GET", let authorization,
              request.value(forHTTPHeaderField: "Authorization") == authorization
        else { throw ProofFailure.unexpectedResult("rollback transport accepted unexpected request") }
        return try await session.data(for: request)
    }
}
#endif
