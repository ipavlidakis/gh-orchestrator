import Foundation
import GitHubCore

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state: BackendXPCState

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
        let incarnation = UUID()
        let diagnostics = BackendXPCDiagnosticRecorder()
#if RUST_DASHBOARD_FIXTURE
        let runtime = BackendXPCServiceRuntime(
            incarnation: incarnation, transport: BackendNativeProbeHTTPTransport(), metricsRecorder: diagnostics,
            dashboardListing: { try await RustDashboardFixture.load($0, $1) }
        )
#else
#if BACKEND_NATIVE_PROBE
        let transport = BackendNativeProbeHTTPTransport()
#else
        let transport = URLSessionGitHubHTTPTransport(session: .shared)
#endif
        let runtime = BackendXPCServiceRuntime(
            incarnation: incarnation, transport: transport, metricsRecorder: diagnostics
        )
#endif
        state = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation
        )
        diagnostics.bind(state)
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }
}
