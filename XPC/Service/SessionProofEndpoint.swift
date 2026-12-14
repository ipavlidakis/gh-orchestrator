#if XPC_SESSION_PROOF
import Foundation

final class SessionProofEndpoint: NSObject, XPCSessionProof {
    private let probe: TransportProbeService
    let session = XPCServiceSession()

    init(probe: TransportProbeService) {
        self.probe = probe
    }

    func echo(_ nonce: String, reply: @escaping (String, Int32, String) -> Void) {
        guard UUID(uuidString: nonce) != nil else { return reply("", 0, "") }
        session.authorizeHandshake()
        probe.echo(nonce, reply: reply)
    }

    func prepareSession(reply: @escaping (String?, Data?) -> Void) {
        let offer = session.prepare()
        reply(offer?.id.uuidString, offer?.publicKey)
    }

    func installSession(
        _ offer: String, accountGeneration: String, encapsulatedKey: Data, ciphertext: Data,
        reply: @escaping (Bool) -> Void
    ) {
        guard let id = UUID(uuidString: offer), let generation = UUID(uuidString: accountGeneration) else {
            return reply(false)
        }
        reply(session.install(.init(
            offer: id, generation: generation, encapsulatedKey: encapsulatedKey, ciphertext: ciphertext
        )))
    }

    func checkSession(_ generation: String, reply: @escaping (Bool) -> Void) {
        guard let generation = UUID(uuidString: generation) else { return reply(false) }
        reply((try? session.checkCurrent(generation: generation)) != nil)
    }
}
#endif
