import Foundation

guard let peerIdentity = XPCPeerIdentity() else {
    fatalError("Missing or invalid XPC client signing configuration")
}

#if XPC_TRANSPORT_PROOF || XPC_SESSION_PROOF
let delegate = TransportProbeService(peerIdentity: peerIdentity)
#else
let delegate = BackendXPCListener(peerIdentity: peerIdentity)
#endif
let listener = NSXPCListener.service()
listener.delegate = delegate
listener.resume()
