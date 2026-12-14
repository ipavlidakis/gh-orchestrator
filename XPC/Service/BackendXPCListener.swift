import Foundation

final class BackendXPCListener: NSObject, NSXPCListenerDelegate {
    private let peerIdentity: XPCPeerIdentity
    private let state: BackendXPCState

    init(peerIdentity: XPCPeerIdentity) {
        self.peerIdentity = peerIdentity
        let incarnation = UUID()
        state = BackendXPCState(
            runtime: BackendXPCServiceRuntime(incarnation: incarnation), requiresSessionInstallation: true, incarnation: incarnation
        )
    }

    func listener(_ listener: NSXPCListener, shouldAcceptNewConnection connection: NSXPCConnection) -> Bool {
        BackendXPCEndpoint(state: state).install(on: connection, requirement: peerIdentity.requirement)
        return true
    }
}
