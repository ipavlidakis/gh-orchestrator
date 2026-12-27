#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
import GHOrchestratorCore
import Testing
@testable import GHOrchestrator

struct BundledRustIntegratedFixtureTests {
    @MainActor
    @Test(.timeLimit(.minutes(1)))
    func authorizedSessionOwnsDashboardSettingsAndViewerOnOneSignedLease() async throws {
        let endpoint = try #require(ProcessInfo.processInfo.environment["GH_RUST_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)))
        let identity = try #require(XPCPeerIdentity())
        let required = BackendXPCCapability.ordinary.union([.rustIntegratedFixture])
        let signedOut = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: required)
        let store = GitHubCLICredentialStore()
        let broker = try XPCSessionBroker(credentials: AppGitHubCredentials(store: store), dashboardFixtureEndpoint: endpoint)
        let beforeAuthorization = await broker.accountGeneration
        #expect(signedOut.peer.capabilities == required)
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await signedOut.client.send(.rustFixtureRead(account: beforeAuthorization), on: signedOut.peer)
        }
        await signedOut.client.shutdown()
        let preAuthentication = BackendXPCClient(requiredCapabilities: [.accountCheckFixture]) { _, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: identity.identifier), requirement: identity.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self), onLoss: onLoss
            )
        }
        let login = try await GitHubCLIAuthorization(client: preAuthentication, broker: broker).authorize(
            token: XPCSessionMaterial.rustFixtureToken, port: XPCSessionMaterial.rustFixturePort(endpoint),
            requiring: .accountCheckFixture
        )
        #expect(login == "signed-rust-fixture")
        let saved = try #require(store.loadSession())
        #expect(saved.username == login)
        #expect(saved.accessToken == XPCSessionMaterial.rustFixtureToken)
        let account = await broker.accountGeneration
        #expect(account != beforeAuthorization)
        let connection = try await BundledRustViewerFilesFixtureTests.Connection.connect(identity, requiring: required)
        let peer = connection.peer
        let client = connection.client
        let channel = connection.channel
        #expect(signedOut.channel !== channel)
        let attempt = try await broker.beginConnection()
        let control = XPCVerifiedSessionConnection(
            id: peer.connectionID, verifiedConnection: channel.physicalConnection, isCurrent: { channel.isCurrent }
        )
        let receipt = try #require(try await broker.provision(on: control, for: attempt))
        #expect(receipt.accountGeneration == account)
        let dashboard = try await connection.configureAndSubscribe(refresh: false)
        let generation = dashboard.checkpoint.generation
        async let discovery = client.send(.read(.settings(.repositories), generation: generation), on: peer)
        async let user = client.send(.rustFixtureRead(account: account), on: peer)
        let reference = try await connection.reference(dashboard)
        #expect(reference.address == .init(owner: "fixture", repository: "project", number: 1))
        #expect(reference.generation == generation)
        #expect(try await client.send(.rustDashboard(.resolve(reference)), on: peer) == .rustDashboard(.resolved))
        try await connection.bind(reference, subscription: dashboard.id)
        guard case .summary(let summary) = try await connection.read(.summary, reference: reference),
              case .read(.settings(.repositories(let repositories)), let servedGeneration) = try await discovery
        else { throw BackendXPCFailure.invalidMessage }
        #expect(summary.id == "PR_fixture")
        #expect(repositories.count == 101 && servedGeneration == generation)
        let currentUser = try await user
        #expect(currentUser == .rustFixtureRead(Data(#"{"login":"signed-rust-fixture"}"#.utf8)))
        let files = try await connection.files(reference)
        #expect(files.changedFiles == 101 && files.files.nodes.count == 100)
        let before = try await connection.audit(account)
        #expect(before.swiftEntries == 0)
        #expect(before.attempts == 7)
        let diagnostics = try await connection.subscribe(.diagnostics)
        guard case .snapshot(let event) = diagnostics.delivery,
              case .snapshot(.diagnostics(let records)) = event.update else { throw BackendXPCFailure.invalidMessage }
        #expect(records.count == 7)
        #expect(records.allSatisfy { $0.status == 200 && ($0.responseBytes ?? 0) > 0 && !$0.endpoint.contains("?") })
        #expect(records.contains { $0.operation == "PRViewer" })
        #expect(try await client.send(.unsubscribe(diagnostics.id), on: peer) == .acknowledged)
        try await verifyLargeViewerReads(connection, reference: reference, endpoint: endpoint)
        let loaded = try await connection.audit(account)
        #expect(try await client.send(.unsubscribe(dashboard.id), on: peer) == .acknowledged)
        await #expect(throws: BackendXPCFailure.expiredReference) {
            try await connection.read(.summary, reference: reference)
        }
        let after = try await connection.audit(account)
        #expect(after.attempts == loaded.attempts && after.swiftEntries == 0)
        print("RUST_INTEGRATED_FIXTURE helperPID=\(connection.channel.physicalConnection.processIdentifier) audit=\(after)")
        try await verifyLargeSettingsPages(connection, generation: generation, endpoint: endpoint)
        try await verifyRepositoryChecks(connection, generation: generation)
        _ = try await client.send(.retireAccount(account), on: peer)
        await client.shutdown()
        try await broker.signOut()
        #expect(try store.loadSession() == nil)
        await broker.shutdown()
    }

    /// Every page is above the 256 KiB bound of ordinary reads. An oversized page fails alone, and the same read then loads.
    private func verifyLargeViewerReads(
        _ connection: BundledRustViewerFilesFixtureTests.Connection, reference: BackendXPCReference, endpoint: URL
    ) async throws {
        func serve(_ mode: String) async throws {
            let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "large-reads/\(mode)"))
            try #require((response as? HTTPURLResponse)?.statusCode == 204)
        }
        for operation in [BackendXPCViewerRead.Operation.files(after: nil), .checks(after: nil), .activity(after: nil), .threads(after: nil)] {
            try await serve("oversized")
            await #expect(throws: BackendXPCFailure.responseTooLarge) {
                try await connection.read(operation, reference: reference)
            }
            try await serve("large")
            let result = try await connection.read(operation, reference: reference)
            if case .threads(let threads) = result {
                #expect(threads.nodes.flatMap(\.comments.nodes).contains { $0.body.utf8.count > 50_000 })
            }
        }
        let catalog = try await connection.files(reference)
        for (number, count) in [(1, 100), (2, 1)] {
            let page = BackendXPCViewerPatchPage(id: UUID(), number: number, revision: catalog.revision)
            try await serve("oversized")
            await #expect(throws: BackendXPCFailure.responseTooLarge) { try await connection.patch(page, reference: reference) }
            try await serve("large")
            var chunk = try await connection.patch(page, reference: reference)
            var bytes = chunk.bytes
            while let offset = chunk.nextOffset {
                chunk = try await connection.patch(page, offset: offset, reference: reference)
                bytes.append(chunk.bytes)
            }
            let patches = try JSONDecoder().decode([PRDiffPatch].self, from: bytes)
            #expect(patches.count == count && patches.allSatisfy { $0.patch?.contains("+let value140 = ") == true })
            // The first page is also above the 1 MiB that the host keeps for bridge results.
            #expect(count == 1 || bytes.count > 1024 * 1024)
        }
        try await serve("normal")
    }

    /// Both discovery pages and the run listing are above the 256 KiB bound of the other reads.
    private func verifyLargeSettingsPages(
        _ connection: BundledRustViewerFilesFixtureTests.Connection, generation: BackendXPCGeneration, endpoint: URL
    ) async throws {
        func serve(_ mode: String) async throws {
            let (_, response) = try await URLSession.shared.data(from: endpoint.appending(path: "settings/\(mode)"))
            try #require((response as? HTTPURLResponse)?.statusCode == 204)
        }
        func discover() async throws -> [ObservedRepository] {
            guard case .read(.settings(.repositories(let repositories)), _) = try await connection.client.send(
                .read(.settings(.repositories), generation: generation), on: connection.peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return repositories
        }
        try await serve("oversized")
        await #expect(throws: BackendXPCFailure.responseTooLarge) { try await discover() }
        try await serve("large")
        let repositories = try await discover()
        #expect(repositories.count == 162)
        #expect(repositories.map(\.fullName).filter { $0.contains("webrtc") } == ["fixture/webrtc", "fixture/webrtc-samples"])
        let jobs = BackendXPCSettingsRead.jobNames(
            .init(owner: "fixture", name: "project"),
            workflow: .init(id: 42, name: "Build", path: ".github/build.yml", state: "active")
        )
        guard case .read(let names, _) = try await connection.client.send(
            .read(.settings(jobs), generation: generation), on: connection.peer
        ) else { throw BackendXPCFailure.invalidMessage }
        #expect(names == .settings(.jobNames(["Build", "Test"])))
        try await serve("normal")
    }

    private func verifyRepositoryChecks(
        _ connection: BundledRustViewerFilesFixtureTests.Connection, generation: BackendXPCGeneration
    ) async throws {
        func check(_ name: String, owner: String = "orbit") async throws -> BackendXPCReadResult {
            let read = BackendXPCRead.settings(.repository(.init(owner: owner, name: name)))
            guard case .read(let result, _) = try await connection.client.send(
                .read(read, generation: generation), on: connection.peer
            ) else { throw BackendXPCFailure.invalidMessage }
            return result
        }
        #expect(try await check("PUBLIC") == .settings(.repository(.init(owner: "Orbit", name: "Public"))))
        let failures: [(String, BackendXPCSettingsFailure.Reason)] = [
            ("missing", .requestStatus(404)), ("renamed", .requestStatus(301)), ("denied", .requestStatus(403)),
            ("saml", .denied(.samlRequired)), ("network", .denied(.ipNotAllowed)), ("oauth", .denied(.oauthAppRestricted)),
            ("..", .invalidRepository), ("public?page=2", .invalidRepository)
        ]
        for (name, reason) in failures {
            await #expect(throws: BackendXPCFailure.settings(.init(feature: .repository, reason: reason))) {
                try await check(name)
            }
        }
    }
}
#endif
