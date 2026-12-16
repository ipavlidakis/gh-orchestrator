import Foundation
#if !RUST_ONLY_BACKEND
import GitHubCore
#endif

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state: BackendXPCState

#if RUST_ONLY_BACKEND
    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
        state = BackendXPCState()
    }
#else
    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
        let incarnation = UUID()
        let diagnostics = BackendXPCDiagnosticRecorder()
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        let transport = BackendNativeProbeHTTPTransport()
#else
        let transport = URLSessionGitHubHTTPTransport(session: .shared)
#endif
        let runtime = BackendXPCServiceRuntime(
            incarnation: incarnation, transport: transport, metricsRecorder: diagnostics,
            dashboardListing: Self.loadDashboard
        )
        state = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation
        )
        diagnostics.bind(state)
    }

    private static func loadDashboard(_ client: GitHubClient, _ request: DashboardListingRequest) async throws -> DashboardListing {
#if RUST_DASHBOARD_FIXTURE
        guard let session = BackendXPCSessionContext.current else { throw BackendXPCFailure.signedOut }
        let engine = try session.dashboardEngine()
#if BACKEND_NATIVE_PROBE
        return try await BackendNativeProbeHTTPTransport.$dashboardEngine.withValue(engine) {
            try await loadDashboard(client, request, using: engine)
        }
#else
        return try await loadDashboard(client, request, using: engine)
#endif
#else
        return try await client.loadDashboard(request)
#endif
    }

#if RUST_DASHBOARD_FIXTURE
    private static func loadDashboard(
        _ client: GitHubClient, _ request: DashboardListingRequest, using engine: BackendXPCDashboardEngine
    ) async throws -> DashboardListing {
        switch engine {
        case .swift: try await client.loadDashboard(request)
        case .rust: try await RustDashboardFixture.load(client, request)
        }
    }
#endif

#endif

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }
}
