import CryptoKit
import Foundation

/// Protects ordinary messages if Foundation reconnects before the interruption callback reaches the client.
struct BackendXPCSeal: Sendable {
    enum Direction: String { case request, reply }

    private let key: SymmetricKey
    init(
        privateKey: Curve25519.KeyAgreement.PrivateKey, peerKey: Data,
        nonce: UUID, incarnation: UUID, version: UInt16
    ) throws {
        let peer = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: peerKey)
        let sharedSecret = try privateKey.sharedSecretFromKeyAgreement(with: peer)
        key = sharedSecret.hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: Data(nonce.uuidString.utf8),
            sharedInfo: Data("GHOrchestrator Backend XPC \(version) \(incarnation.uuidString)".utf8), outputByteCount: 32
        )
    }

    func encode<Value: Encodable>(_ value: Value, as direction: Direction) throws -> Data {
        let data = try BackendXPCCodec.encode(value)
        return try ChaChaPoly.seal(data, using: key, authenticating: Data(direction.rawValue.utf8)).combined
    }

    func decode<Value: Decodable>(_ type: Value.Type, from sealed: Data, as direction: Direction) throws -> Value {
        // ChaChaPoly adds a 12-byte nonce and a 16-byte tag.
        guard sealed.count <= BackendXPCCodec.maximumMessageBytes + 28 else { throw BackendXPCFailure.responseTooLarge }
        let box = try ChaChaPoly.SealedBox(combined: sealed)
        let data = try ChaChaPoly.open(box, using: key, authenticating: Data(direction.rawValue.utf8))
        return try BackendXPCCodec.decode(type, from: data)
    }
}
