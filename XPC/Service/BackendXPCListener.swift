import Foundation

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state: BackendXPCState

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
        let incarnation = UUID()
        let diagnostics = BackendXPCDiagnosticRecorder()
        state = BackendXPCState(
            runtime: BackendXPCServiceRuntime(incarnation: incarnation, metricsRecorder: diagnostics),
            requiresSessionInstallation: true, incarnation: incarnation
        )
        diagnostics.bind(state)
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }
}
