import Foundation
import struct GHOrchestratorCore.GitHubSession
import Testing
@testable import GHOrchestrator

struct BackendXPCServiceRuntimeTests {
    @Test(.timeLimit(.minutes(1)))
    func signedOperationsUseTheActiveAccountAndRetireAnInterruptedRead() async throws {
        let transport = try BackendXPCHTTPFixture()
        let diagnostics = BackendXPCDiagnosticRecorder()
        let runtime = BackendXPCServiceRuntime(
            transport: transport, apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!, metricsRecorder: diagnostics
        )
        let state = BackendXPCState(runtime: runtime, requiresSessionInstallation: true)
        diagnostics.bind(state)
        let identifier = try #require(Bundle.main.bundleIdentifier)
        let team = try #require(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: state, requirement: requirement, installsSession: true)
        defer { listener.invalidate() }
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: UUID().uuidString, tokenType: "Bearer", username: "service-fixture"
        ))
        let broker = XPCSessionBroker(credentials: AppGitHubCredentials(store: store))
        let connection = XPCBackendConnection(broker: broker, requirement: requirement) {
            NSXPCConnection(listenerEndpoint: listener.endpoint)
        }
        let scope = XPCBackendRequestScope(connection: connection)

        let listing = try await scope.read(.repositories(after: nil))
        #expect(listing == .repositories(.init(items: [.init(
            owner: "fixture", name: "project", url: URL(string: "https://github.com/fixture/project")!
        )], next: nil)))
        let initialGeneration = await state.generation

        await transport.holdNextDiscovery()
        let interrupted = Task { try await scope.read(.repositories(after: nil)) }
        let deadline = ContinuousClock.now + .seconds(2)
        while await !transport.discoveryIsPending, ContinuousClock.now < deadline {
            try await Task.sleep(for: .milliseconds(5))
        }
        try #require(await transport.discoveryIsPending)
        await connection.disconnect()
        await transport.releaseDiscovery()
        await #expect(throws: (any Error).self) { try await interrupted.value }

        let reconnected = try await scope.read(.repositories(after: nil))
        #expect(reconnected == listing)
        #expect(await state.generation == initialGeneration)
        #expect(await transport.routes == [.repositories, .repositories, .repositories])

        try await connection.signOut()
        #expect(try store.loadSession() == nil)
        #expect(await state.generation != initialGeneration)
        await #expect(throws: BackendXPCFailure.signedOut) {
            try await scope.read(.repositories(after: nil))
        }

        let authorization = try await broker.beginAuthorization()
        try await broker.commitAuthorization(.init(
            accessToken: UUID().uuidString, tokenType: "Bearer", username: "replacement-fixture"
        ), using: authorization)
        await #expect(throws: BackendXPCFailure.staleGeneration) {
            try await scope.read(.repositories(after: nil))
        }
        #expect(await transport.routes.count == 3)
        let replacement = XPCBackendRequestScope(connection: connection)
        #expect(try await replacement.read(.repositories(after: nil)) == listing)
        #expect(await transport.routes.count == 4)

        let replacedGeneration = await state.generation
        await transport.rejectDiscovery()
        await #expect(throws: (any Error).self) {
            try await replacement.read(.repositories(after: nil))
        }
        #expect(await state.generation != replacedGeneration)
        #expect(try store.loadSession()?.username == "replacement-fixture")
        await connection.disconnect()
        await #expect(throws: XPCSessionControlError.rejected) {
            try await connection.status()
        }
        #expect(await transport.routes.count == 5)
    }
}
