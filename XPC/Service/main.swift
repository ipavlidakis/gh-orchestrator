import Foundation

guard let peerIdentity = XPCPeerIdentity() else {
    fatalError("Missing or invalid XPC client signing configuration")
}

let delegate = TransportProbeService(peerIdentity: peerIdentity)
let listener = NSXPCListener.service()
listener.delegate = delegate
listener.resume()
