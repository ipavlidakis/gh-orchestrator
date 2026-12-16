#if RUST_BACKEND_BRIDGE_TESTS && RUST_BACKEND_RUNTIME
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import GitHubCore
import Testing
@testable import GHOrchestrator

@MainActor
@Suite(.serialized)
struct BundledRustFrontendBridgeTests {
    @Test(.timeLimit(.minutes(1)))
    func signedDashboardFeedKeepsAuthorityAcrossReconnectAndReplacesItAcrossHelperDeath() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        let identity = try #require(XPCPeerIdentity())
        let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
        ))
        let broker = try XPCSessionBroker(credentials: .init(store: store), dashboardFixtureEndpoint: endpoint)
        let connection = XPCBackendConnection(peer: identity, broker: broker, requiring: required)
        let host = RustFrontendBackendHost(connection: connection, broker: broker)
        let client = BridgeClient(host)
        defer { client.shutdown() }
        let status = try await client.request(.status)
        let authority = try #require(status.authority)
        guard case .ready(let version, let capabilities, _) = status.reply else { throw BackendXPCFailure.invalidMessage }
        #expect(version == 2 && Set(capabilities) == required)
        let original = try await connection.oauthFixtureStatus()
        let pid = original.channel.physicalConnection.processIdentifier
        try BundledRustBackendFixtureTests.verifyFixtureHelper(pid)

        let applied = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(dashboardPullRequestScope: .reviewRequested, graphQLSearchResultLimit: 8)),
            retiredNotificationScopes: []
        )
        _ = try await client.request(.configure(applied), authority: authority)
        let rejected = BackendXPCConfigurationChange(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(dashboardPullRequestScope: .mine, graphQLSearchResultLimit: 2)),
            retiredNotificationScopes: []
        )
        let pinned = try await connection.requestContext()
        let cancelledConfigure = Task {
            withUnsafeCurrentTask { $0?.cancel() }
            try await connection.configure(rejected, in: pinned)
        }
        await #expect(throws: CancellationError.self) { try await cancelledConfigure.value }
        #expect(try await connection.requestContext().configurationID == applied.id)
        let scope = try client.open(.dashboard(.reviewRequested))
        let (first, row, handle) = try await findRow(client, scope: scope)
        let reference = try #require(row.reference)
        try await control("dashboard-details-fixture/external", endpoint)
        let checks = try await client.request(
            .dashboardChecks(reference: handle, limit: 9), scope: scope, authority: authority
        )
        guard case .read(.dashboard(.checks(let details))) = checks.reply else { throw BackendXPCFailure.invalidMessage }
        #expect(details.externalChecks.map(\.name) == ["External CI"])
        let foreign = try client.open(.dashboard(.reviewRequested))
        #expect(await client.failure(
            .dashboardChecks(reference: handle, limit: 9), scope: foreign, authority: authority
        ) == .backend(.expiredReference))
        _ = try await client.feed(foreign, wait: false)
        try await control("dashboard-details-fixture/hold-comments", endpoint)
        let limits = BackendXPCDashboardQueryLimits(.init(
            searchResultLimit: 8, reviewThreadLimit: 8, reviewThreadCommentLimit: 4, checkContextLimit: 9
        ))
        let pendingRead = Task {
            await client.failure(
                .read(.dashboard(.reviewComments(reference, limits: limits))), scope: foreign, authority: authority
            )
        }
        try await control("dashboard-details-fixture/arrived", endpoint)
        client.close(foreign)
        #expect(await pendingRead.value == .backend(.expiredReference))
        try await control("dashboard-details-fixture/release", endpoint)

        let before = try await traffic(endpoint)
        let initialAudit = try await connection.frontendFixtureAudit()
        #expect(initialAudit.swiftEntries == 0 && initialAudit.attempts > 0)
        await connection.disconnect()
        await #expect(throws: CancellationError.self) { try await connection.configure(rejected, in: pinned) }
        let quiet = try await client.request(.synchronize(wait: false), scope: scope)
        guard case .feed(let replay, let replayReferences) = quiet.reply else { throw BackendXPCFailure.invalidMessage }
        #expect(quiet.authority == authority && !replay.changed && replay.checkpoint == first.checkpoint)
        #expect(replayReferences.first(where: { $0.address == row.address })?.handle == handle)
        let replayTraffic = try await traffic(endpoint)
        #expect(replayTraffic == before)
        let replayAudit = try await connection.frontendFixtureAudit()
        #expect(replayAudit.attempts == initialAudit.attempts && replayAudit.swiftEntries == 0)
        let sameHelper = try await connection.oauthFixtureStatus()
        #expect(sameHelper.channel.physicalConnection.processIdentifier == pid)
        #expect(sameHelper.receipt.connectionID != original.receipt.connectionID)

        try BundledRustBackendFixtureTests.stopFixtureHelper(pid)
        await connection.disconnect()
        let (replacement, newRow, newHandle) = try await findRow(client, scope: scope)
        #expect(replacement.checkpoint.incarnation != first.checkpoint.incarnation)
        #expect(newRow.reference?.id == reference.id)
        #expect(newRow.reference?.incarnation != reference.incarnation)
        #expect(newHandle != handle)
        let newStatus = try await client.request(.status)
        let newAuthority = try #require(newStatus.authority)
        #expect(newAuthority != authority)
        #expect(try await connection.requestContext().configurationID == applied.id)
        let fresh = try await connection.oauthFixtureStatus()
        let replacementPID = fresh.channel.physicalConnection.processIdentifier
        #expect(replacementPID != pid)
        try BundledRustBackendFixtureTests.verifyFixtureHelper(replacementPID)
        let replacementTraffic = try await traffic(endpoint)
        let quietCalls = try trafficCount(replayTraffic) - trafficCount(before)
        let freshCalls = try trafficCount(replacementTraffic) - trafficCount(replayTraffic)
        #expect(freshCalls > 0)
        let replacementAudit = try await connection.frontendFixtureAudit()
        #expect(replacementAudit.swiftEntries == 0 && replacementAudit.attempts > 0)
        print("FRONTEND_BRIDGE_REPLAY same-helper=\(pid) replacement=\(replacementPID) quietHTTP=\(quietCalls) replacementHTTP=\(freshCalls)")
        #expect(await client.failure(
            .dashboardChecks(reference: handle, limit: 9), scope: scope, authority: authority
        ) == .backend(.staleGeneration))
        #expect(await client.failure(
            .dashboardChecks(reference: handle, limit: 9), scope: scope, authority: newAuthority
        ) == .backend(.expiredReference))
        #expect(await client.failure(
            .read(.dashboard(.reviewComments(reference, limits: limits))), scope: scope, authority: newAuthority
        ) == .backend(.expiredReference))
        #expect(try await connection.frontendFixtureAudit().attempts == replacementAudit.attempts)
        try await control("dashboard-details-fixture/external", endpoint)
        let currentChecks = try await client.request(
            .dashboardChecks(reference: newHandle, limit: 9), scope: scope, authority: newAuthority
        )
        guard case .read(.dashboard(.checks(let refreshed))) = currentChecks.reply else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(refreshed.externalChecks.map(\.name) == ["External CI"])
        #expect(try await connection.frontendFixtureAudit().attempts == replacementAudit.attempts + 3)
        client.close(scope)
        _ = try await client.request(.signOut)
        let beforeAccountChange = try await traffic(endpoint)
        try store.saveSession(GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture-replacement"
        ))
        let replacementAccount = try await client.request(.status)
        #expect(replacementAccount.authority != newAuthority)
        #expect(try await connection.requestContext().configurationID == nil)
        #expect(try await traffic(endpoint) == beforeAccountChange)
        #expect(await client.failure(.configure(rejected), authority: newAuthority) == .backend(.staleGeneration))
        _ = try await client.request(.signOut)
        try BundledRustBackendFixtureTests.stopFixtureHelper(replacementPID)
    }

    @Test(.timeLimit(.minutes(1)))
    func writesPreserveTheCommandAcrossCancellationAndReadOnlyConfirmation() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_ACTIONS_WRITES_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        let identity = try #require(XPCPeerIdentity())
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: XPCSessionMaterial.rustFixtureToken, tokenType: "Bearer", username: "fixture"
        ))
        let broker = try XPCSessionBroker(credentials: .init(store: store), dashboardFixtureEndpoint: endpoint)
        let connection = XPCBackendConnection(
            peer: identity, broker: broker, requiring: BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
        )
        let host = RustFrontendBackendHost(connection: connection, broker: broker)
        let client = BridgeClient(host)
        defer { client.shutdown() }
        let authority = try #require(try await client.request(.status).authority)
        let signed = try await connection.oauthFixtureStatus()
        let pid = signed.channel.physicalConnection.processIdentifier
        try BundledRustBackendFixtureTests.verifyFixtureHelper(pid)
        _ = try await client.request(.configure(.init(
            id: UUID(), dashboardScope: UUID(), notificationScope: UUID(),
            configuration: .init(AppSettings(
                dashboardPullRequestScope: .mine, pollingIntervalSeconds: 60, graphQLSearchResultLimit: 2
            )),
            retiredNotificationScopes: []
        )), authority: authority)
        let scope = try client.open(.dashboard(.authored))
        let (_, row, _) = try await findRow(client, scope: scope, owner: "fixture")
        let reference = try #require(row.reference)
        let command = UUID()
        let write = BackendXPCWrite.dashboard(.rerunJob(reference, runID: 99, jobID: 50, command: command))
        #expect(await client.failure(.write(write, command: UUID()), scope: scope, authority: authority)
            == .backend(.invalidMessage))
        try await control("actions-writes-fixture/begin/accepted-job", endpoint)
        let completed = try await client.request(.write(write, command: command), scope: scope, authority: authority)
        guard case .written(.dashboard(.rerunAccepted)) = completed.reply else { throw BackendXPCFailure.invalidMessage }
        let receipt = try await client.request(
            .read(.dashboard(.confirmRetry(reference, runID: 99, jobID: 50, command: command))),
            scope: scope, authority: authority
        )
        guard case .read(.dashboard(.retryConfirmed(true))) = receipt.reply else { throw BackendXPCFailure.invalidMessage }
        #expect(await client.failure(.write(write, command: command), scope: scope, authority: authority)
            == .backend(.alreadySubmitted))
        #expect(try await writeTrace(endpoint).filter(\.mutationApplied).count == 1)

        try await control("actions-writes-fixture/begin/retired-after-start", endpoint)
        let displayed = try await client.request(
            .read(.actionsFeature(.details(.dashboard(reference), target: .run(id: 99)))),
            scope: scope, authority: authority
        )
        guard case .read(.actionsFeature(.details(let selection, _))) = displayed.reply else {
            throw BackendXPCFailure.invalidMessage
        }
        let uncertain = UUID()
        let id = client.next + 1
        let pending = Task {
            await client.failure(
                .write(.actionsFeature(.rerunFailedJobs(selection, command: uncertain)), command: uncertain),
                scope: scope, authority: authority
            )
        }
        try await control("actions-writes-fixture/arrived", endpoint)
        client.cancel(id)
        try await control("actions-writes-fixture/release", endpoint)
        #expect(await pending.value == .backend(.uncertain(command: uncertain)))
        let confirmed = try await client.request(
            .read(.actionsFeature(.confirmRetry(selection, command: uncertain))), scope: scope, authority: authority
        )
        guard case .read(.actionsFeature(.retryConfirmed(let result))) = confirmed.reply else {
            throw BackendXPCFailure.invalidMessage
        }
        let calls = try await writeTrace(endpoint)
        #expect(calls.filter(\.mutationApplied).count == 1)
        #expect(result || calls.last?.operation == "confirmation-run")
        client.close(scope)
        _ = try await client.request(.signOut)
        try BundledRustBackendFixtureTests.stopFixtureHelper(pid)
    }

    @Test(.timeLimit(.minutes(1)))
    func heldDeviceRepliesCannotPublishAnExpiredOrCancelledSession() async throws {
        let endpoint = try #require(
            ProcessInfo.processInfo.environment["GH_RUST_OAUTH_TERMINAL_FIXTURE_URL"].flatMap(URL.init(string:))
        )
        let identity = try #require(XPCPeerIdentity())
        let image = try SyntheticOAuthCredentialImage()
        let storage = SyntheticOAuthCredentialStorage(image: image)
        let store = ProvisionalOAuthCredentialStore(storage: storage)
        let broker = try XPCSessionBroker(credentials: .init(store: store), dashboardFixtureEndpoint: endpoint)
        let connection = XPCBackendConnection(peer: identity, broker: broker, requiring: [.rustIntegratedFixture])
        let host = RustFrontendBackendHost(connection: connection, broker: broker) { showCode in
            let preAuth = BackendXPCClient(capabilities: [], requiredCapabilities: [.rustOAuthFixture]) { _, onLoss in
                BackendXPCMachConnection(peer: identity, onLoss: onLoss)
            }
            try await RustOAuthFixtureAuthorization(client: preAuth, broker: broker).authorize(at: endpoint, showCode: showCode)
            return try image.legacySession()?.username
        }
        let client = BridgeClient(host)
        defer { client.shutdown() }
        let originalAccount = await broker.accountGeneration
        for (phase, expected) in [
            ("denied", RustFrontendBackendFailure.authorizationDenied),
            ("expired", .deviceCodeExpired)
        ] {
            try await control("oauth/terminal/\(phase)", endpoint)
            #expect(await client.failure(.authorize) == expected)
            #expect(await broker.accountGeneration == originalAccount)
            #expect(storage.durableReplacementCount == 0)
        }

        try await control("oauth/terminal/normal", endpoint)
        for phase in ["device-code", "token", "account"] {
            try await control("oauth/gate/\(phase)", endpoint)
            let id = client.next + 1
            var prompts = 0
            let pending = Task {
                try await client.request(.authorize) { prompt in
                    #expect(prompt.code == "TEST-OAUTH")
                    prompts += 1
                }
            }
            try await control("oauth/gate/arrived", endpoint)
            client.cancel(id)
            try await control("oauth/gate/release", endpoint)
            await #expect(throws: RustFrontendBackendFailure.backend(.cancelled)) { try await pending.value }
            #expect(prompts == (phase == "device-code" ? 0 : 1))
            #expect(await broker.accountGeneration == originalAccount)
            #expect(storage.durableReplacementCount == 0)
            #expect(try image.legacySession() == nil)
        }

        let authorized = try await client.request(.authorize)
        guard case .authorized(let account) = authorized.reply else { throw BackendXPCFailure.invalidMessage }
        #expect(account == "signed-rust-fixture")
        #expect(await broker.accountGeneration != originalAccount)
        // The image storage records both the private stage and its atomic publication.
        #expect(storage.durableReplacementCount == 2)
        let publication = try image.read()
        #expect(publication.stage == nil && publication.committedAuthorization != nil)
        #expect(try image.legacySession()?.username == account)
        #expect(try await client.request(.status).authority != nil)
        _ = try await client.request(.signOut)
        #expect(try image.legacySession() == nil)
    }

    private func findRow(
        _ client: BridgeClient, scope: UInt64, owner: String? = nil
    ) async throws -> (BackendXPCSubscriptionClient.State, BackendXPCDashboardRow, UUID) {
        for _ in 0..<4 {
            let (state, references) = try await client.delivery(scope, wait: true)
            if case .dashboard(let snapshot) = state.snapshot,
               let row = snapshot.rows.first(where: { owner == nil || $0.address.owner == owner }),
               let handle = references.first(where: { $0.address == row.address })?.handle {
                return (state, row, handle)
            }
        }
        throw BackendXPCFailure.invalidMessage
    }

    private func traffic(_ endpoint: URL) async throws -> Data {
        let (bytes, _) = try await URLSession.shared.data(from: endpoint.appending(path: "dashboard/trace"))
        return bytes
    }

    private func trafficCount(_ bytes: Data) throws -> Int {
        struct Call: Decodable { let status: Int }
        return try JSONDecoder().decode([Call].self, from: bytes).count
    }

    private func control(_ path: String, _ endpoint: URL) async throws {
        let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: path))
        try #require((response as? HTTPURLResponse)?.statusCode == 204)
    }

    private struct WriteCall: Decodable {
        let operation: String
        let mutationApplied: Bool
    }

    private func writeTrace(_ endpoint: URL) async throws -> [WriteCall] {
        let (bytes, _) = try await URLSession.shared.data(from: endpoint.appending(path: "actions-writes-fixture/trace"))
        return try JSONDecoder().decode([WriteCall].self, from: bytes)
    }

}

@MainActor
@Suite(.serialized)
struct BundledRustFrontendProductionBridgeTests {
    @Test(.timeLimit(.minutes(1)))
    func installedProductionCapabilityRestoresAndBindsDirectViewerWithoutGitHubHTTP() async throws {
        let identity = try #require(XPCPeerIdentity())
        let probe = BackendXPCClient(requiredCapabilities: [.rustGitHub]) { _, onLoss in
            BackendXPCMachConnection(peer: identity, onLoss: onLoss)
        }
        let peer = try await probe.ready()
        let verified = try #require(try await probe.channel(for: peer) as? BackendXPCMachConnection)
        let pid = verified.physicalConnection.processIdentifier
        try BundledRustBackendFixtureTests.verifyFixtureHelper(pid)

        let legacy = GitHubSession(accessToken: "synthetic-bridge-admission-only", tokenType: "Bearer", username: "fixture")
        let image = try SyntheticOAuthCredentialImage(session: legacy)
        let store = ProvisionalOAuthCredentialStore(storage: SyntheticOAuthCredentialStorage(image: image))
        let host = try RustFrontendBackendHost.production(credentials: .init(store: store), configuration: nil)
        let client = BridgeClient(host)
        defer { client.shutdown() }
        #expect(await client.failure(.authorize) == .missingOAuthConfiguration)
        let connected = try await client.request(.status)
        let authority = try #require(connected.authority)
        guard case .ready(let version, let capabilities, let account) = connected.reply else {
            throw BackendXPCFailure.invalidMessage
        }
        #expect(version == 2)
        #expect(Set(capabilities) == BackendXPCCapability.ordinary.union([.rustGitHub]))
        #expect(account == legacy.username)

        let address = BackendXPCAddress(owner: "fixture", repository: "project", number: 1)
        let viewer = try client.open(.pullRequest(address))
        let opened = try await client.feed(viewer, wait: false)
        #expect(opened.snapshot == .invalidation)
        #expect(opened.checkpoint.scope == .pullRequest(address))
        let mismatched = BackendXPCAddress(owner: address.owner, repository: address.repository, number: 2)
        #expect(await client.failure(
            .read(.viewer(.init(address: mismatched, operation: .summary))), scope: viewer, authority: authority
        ) == .backend(.expiredReference))
        client.close(viewer)
        _ = try await client.request(.signOut)
        #expect(try image.legacySession() == nil)
        #expect(await client.failure(.status) == .backend(.signedOut))
        // The loopback profile uses a fresh helper and an independent credential image.
        try BundledRustBackendFixtureTests.stopFixtureHelper(pid)
        await probe.shutdown()
        print("FRONTEND_BRIDGE_PRODUCTION appPID=\(ProcessInfo.processInfo.processIdentifier) helperPID=\(pid) v2")
    }

    @Test(.timeLimit(.minutes(1)))
    func rejectsMissingCapabilitiesBeforeOpeningTheCredentialStore() async throws {
        let identity = try #require(XPCPeerIdentity())
        let store = UnreadableStore()
        #expect(throws: RustFrontendBackendFailure.helperUnavailable) {
            _ = try RustFrontendBackendHost.production(
                bundle: Bundle(for: BundleMarker.self), credentials: .init(store: store), configuration: nil
            )
        }
        let broker = XPCSessionBroker(credentials: .init(store: store), usesRustGitHub: true)
        let connection = XPCBackendConnection(
            peer: identity, broker: broker, requiring: [.rustGitHub, .rustIntegratedFixture],
            reportNegotiationFailures: true
        )
        let host = RustFrontendBackendHost(connection: connection, broker: broker)
        let client = BridgeClient(host)
        defer { client.shutdown() }
        #expect(await client.failure(.status) == .incompatibleHelper)

        let wrongPeer = XPCBackendConnection(
            broker: broker, requirement: identity.requirement + " and identifier \"invalid.helper.fixture\"",
            requiring: [.rustGitHub], reportNegotiationFailures: true
        ) { NSXPCConnection(serviceName: identity.identifier) }
        let wrongHost = RustFrontendBackendHost(connection: wrongPeer, broker: broker)
        let wrongClient = BridgeClient(wrongHost)
        defer { wrongClient.shutdown() }
        let rejection = await wrongClient.failure(.status)
        #expect(rejection == .connectionRejected || rejection == .backend(.disconnected))
    }

    @Test(.timeLimit(.minutes(1)))
    func expiredSavedSessionHasATypedFailureBeforePrivateInstall() async throws {
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "synthetic-expired-admission-only", tokenType: "Bearer",
            accessTokenExpirationDate: Date(timeIntervalSince1970: 1), username: "fixture"
        ))
        let host = try RustFrontendBackendHost.production(credentials: .init(store: store), configuration: nil)
        let client = BridgeClient(host)
        defer { client.shutdown() }
        #expect(await client.failure(.status) == .sessionExpired)
    }

    private struct UnreadableStore: GitHubCredentialStore {
        func loadSession() throws -> GitHubSession? {
            Issue.record("A helper without required capabilities reached credential loading")
            throw BackendXPCFailure.denied
        }

        func saveSession(_ session: GitHubSession) throws { Issue.record("Unexpected saved session") }
        func deleteSession() throws { Issue.record("Unexpected session deletion") }
    }

    private final class BundleMarker {}
}

@MainActor
private final class BridgeClient {
    private struct Invocation: Encodable {
        let authority: UUID?
        let request: RustFrontendBackendRequest
    }

    private let handle: UInt64
    private(set) var next: UInt64 = 0

    init(_ host: RustFrontendBackendHost) { handle = RustFrontendBackendABI.register(host) }

    func open(_ kind: BackendXPCScope) throws -> UInt64 {
        let bytes = try BackendXPCCodec.encode(kind)
        var scope: UInt64 = 0
        let status = bytes.withUnsafeBytes {
            ghFrontendBackendOpen(handle, $0.bindMemory(to: UInt8.self).baseAddress, $0.count, &scope)
        }
        try #require(status == 0)
        return scope
    }

    func cancel(_ id: UInt64) { #expect(ghFrontendBackendCancel(handle, id) == 0) }
    func close(_ scope: UInt64) { #expect(ghFrontendBackendClose(handle, scope) == 0) }
    func shutdown() { #expect(ghFrontendBackendShutdown(handle) == 0) }

    func request(
        _ request: RustFrontendBackendRequest, scope: UInt64 = 0, authority: UUID? = nil,
        onPrompt: @escaping (RustFrontendDevicePrompt) -> Void = { _ in }
    ) async throws -> RustFrontendBackendSuccess {
        let bytes = try BackendXPCCodec.encode(Invocation(authority: authority, request: request))
        next += 1
        return try await withCheckedThrowingContinuation { continuation in
            let receiver = BridgeReceiver(prompt: onPrompt, completion: continuation)
            let callbackContext = Unmanaged.passRetained(receiver).toOpaque()
            let status = bytes.withUnsafeBytes {
                ghFrontendBackendSubmit(
                    handle, scope, next, $0.bindMemory(to: UInt8.self).baseAddress, $0.count,
                    callbackContext, bridgeFixtureCallback
                )
            }
            if status != 0 {
                Unmanaged<BridgeReceiver>.fromOpaque(callbackContext).release()
                continuation.resume(throwing: BackendXPCFailure.invalidMessage)
            }
        }
    }

    func failure(
        _ request: RustFrontendBackendRequest, scope: UInt64 = 0, authority: UUID? = nil
    ) async -> RustFrontendBackendFailure? {
        do {
            _ = try await self.request(request, scope: scope, authority: authority)
            return nil
        } catch {
            return .init(error)
        }
    }

    func feed(_ scope: UInt64, wait: Bool) async throws -> BackendXPCSubscriptionClient.State {
        try await delivery(scope, wait: wait).0
    }

    func delivery(
        _ scope: UInt64, wait: Bool
    ) async throws -> (BackendXPCSubscriptionClient.State, [RustFrontendDashboardReference]) {
        guard case .feed(let state, let references) = try await request(.synchronize(wait: wait), scope: scope).reply else {
            throw BackendXPCFailure.invalidMessage
        }
        return (state, references)
    }
}

@MainActor
private final class BridgeReceiver {
    let prompt: (RustFrontendDevicePrompt) -> Void
    let completion: CheckedContinuation<RustFrontendBackendSuccess, any Error>

    init(
        prompt: @escaping (RustFrontendDevicePrompt) -> Void,
        completion: CheckedContinuation<RustFrontendBackendSuccess, any Error>
    ) {
        self.prompt = prompt
        self.completion = completion
    }

    func receive(kind: UInt32, from data: Data) {
        do {
            switch kind {
            case 1:
                prompt(try BackendXPCCodec.decode(RustFrontendDevicePrompt.self, from: data))
            case 2:
                completion.resume(returning: try BackendXPCCodec.decode(
                    RustFrontendBackendSuccess.self, from: data,
                    limit: BackendXPCReadTransfer.maximumResultBytes + BackendXPCCodec.maximumHelloBytes
                ))
            case 3:
                completion.resume(throwing: try BackendXPCCodec.decode(RustFrontendBackendFailure.self, from: data))
            default:
                completion.resume(throwing: BackendXPCFailure.invalidMessage)
            }
        } catch {
            if kind == 1 {
                Issue.record("Device prompt had an invalid ABI payload")
            } else {
                completion.resume(throwing: error)
            }
        }
    }
}

private let bridgeFixtureCallback: RustFrontendBackendCallback = { context, _, kind, bytes, count in
    guard let context, let bytes else { return }
    let unmanaged = Unmanaged<BridgeReceiver>.fromOpaque(context)
    let receiver = kind == 1 ? unmanaged.takeUnretainedValue() : unmanaged.takeRetainedValue()
    let data = Data(bytes: bytes, count: count)
    MainActor.assumeIsolated { receiver.receive(kind: kind, from: data) }
}
#endif
