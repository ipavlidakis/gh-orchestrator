import CryptoKit
import Foundation

/// The private encrypted payload contains only the material needed to make an authenticated request.
struct XPCSessionMaterial: Sendable {
    let accessToken: String
    let tokenType: String
    let expiresAt: Date?
    var dashboardEngine: BackendXPCDashboardEngine = .swift
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE
    var fixtureEndpoint: URL? = nil
#endif

    func validate(at now: Date) throws {
        guard !accessToken.isEmpty, accessToken.utf8.count <= 4_096,
              accessToken.utf8.allSatisfy({ (33...126).contains($0) }),
              !tokenType.isEmpty, tokenType.utf8.count <= 64,
              tokenType.wholeMatch(of: /[A-Za-z][A-Za-z0-9._~+\/-]*/) != nil
        else { throw XPCSessionControlError.invalidCredential }
        if let expiresAt, !expiresAt.timeIntervalSinceReferenceDate.isFinite || expiresAt <= now {
            throw XPCSessionControlError.expired
        }
#if !RUST_DASHBOARD_FIXTURE
        guard dashboardEngine == .swift else { throw XPCSessionControlError.rejected }
#endif
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE
        if let fixtureEndpoint {
            guard BackendNativeProbeHTTPTransport.endpoint(fixtureEndpoint) != nil,
                  "\(tokenType) \(accessToken)" == BackendNativeProbeHTTPTransport.authorization else {
                throw XPCSessionControlError.invalidCredential
            }
        }
#endif
    }

    struct Offer: Sendable {
        let id: UUID
        let publicKey: Data
    }

    struct Installation: Sendable {
        let offer: UUID
        let generation: UUID
        let encapsulatedKey: Data
        let ciphertext: Data
    }

    func seal(for offer: Offer, generation: UUID) throws -> Installation {
        let recipient = try Curve25519.KeyAgreement.PublicKey(rawRepresentation: offer.publicKey)
        var sender = try HPKE.Sender(
            recipientKey: recipient, ciphersuite: .Curve25519_SHA256_ChachaPoly,
            info: Self.context(offer: offer.id, generation: generation)
        )
        return Installation(
            offer: offer.id, generation: generation, encapsulatedKey: sender.encapsulatedKey,
            ciphertext: try sender.seal(JSONEncoder().encode(Payload(material: self)))
        )
    }

    init(accessToken: String, tokenType: String, expiresAt: Date?) {
        self.accessToken = accessToken
        self.tokenType = tokenType
        self.expiresAt = expiresAt
    }

    init(installation: Installation, privateKey: Curve25519.KeyAgreement.PrivateKey) throws {
        // Bound decoding work before attempting to open a message from the other process.
        guard installation.encapsulatedKey.count == 32, installation.ciphertext.count <= 16_384 else {
            throw XPCSessionControlError.rejected
        }
        var recipient = try HPKE.Recipient(
            privateKey: privateKey, ciphersuite: .Curve25519_SHA256_ChachaPoly,
            info: Self.context(offer: installation.offer, generation: installation.generation),
            encapsulatedKey: installation.encapsulatedKey
        )
        let payload = try JSONDecoder().decode(Payload.self, from: recipient.open(installation.ciphertext))
        self.init(accessToken: payload.accessToken, tokenType: payload.tokenType, expiresAt: payload.expiresAt)
        dashboardEngine = payload.dashboardEngine ?? .swift
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE
        fixtureEndpoint = payload.fixtureEndpoint
#endif
    }

    private static func context(offer: UUID, generation: UUID) -> Data {
        Data("GHOrchestrator.XPC.PrivateSession.v1/\(offer.uuidString)/\(generation.uuidString)".utf8)
    }

    private struct Payload: Codable {
        let accessToken: String
        let tokenType: String
        let expiresAt: Date?
        let dashboardEngine: BackendXPCDashboardEngine?
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE
        let fixtureEndpoint: URL?
#endif

        init(material: XPCSessionMaterial) {
            accessToken = material.accessToken
            tokenType = material.tokenType
            expiresAt = material.expiresAt
            dashboardEngine = material.dashboardEngine == .swift ? nil : material.dashboardEngine
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE
            fixtureEndpoint = material.fixtureEndpoint
#endif
        }
    }
}
