import CryptoKit
import Foundation

/// The private encrypted payload contains only the material needed to make an authenticated request.
struct XPCSessionMaterial: Sendable {
    enum Transport: Equatable, Sendable {
#if !RUST_ONLY_BACKEND
        case swift, rustLoopback
#endif
        case rustGitHub
    }

    let accessToken: String
    let tokenType: String
    let expiresAt: Date?
#if RUST_ONLY_BACKEND
    var transport: Transport { .rustGitHub }
#else
    var dashboardEngine: BackendXPCDashboardEngine = .swift
    var rustFixtureEndpoint: URL? = nil
    var usesRustGitHub = false

    var transport: Transport {
        if usesRustGitHub { return .rustGitHub }
        return rustFixtureEndpoint == nil ? .swift : .rustLoopback
    }

    static let rustFixtureToken = "fixture-token"

    static func rustFixturePort(_ endpoint: URL) -> UInt16? {
        guard let components = URLComponents(url: endpoint, resolvingAgainstBaseURL: false),
              components.scheme == "http", components.host == "127.0.0.1",
              components.user == nil, components.password == nil, components.query == nil,
              components.fragment == nil, ["", "/"].contains(components.percentEncodedPath),
              let port = components.port.flatMap(UInt16.init(exactly:)), port > 0 else { return nil }
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        guard components.percentEncodedHost == "127.0.0.1" else { return nil }
#endif
        return port
    }
#endif
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
    var fixtureEndpoint: URL? = nil
#endif

    func validate(at now: Date) throws {
        guard !accessToken.isEmpty, accessToken.utf8.count <= 4_096,
              accessToken.utf8.allSatisfy({ (33...126).contains($0) }),
              !tokenType.isEmpty, tokenType.utf8.count <= 64,
              tokenType.wholeMatch(of: /[A-Za-z][A-Za-z0-9._~+\/-]*/) != nil
        else { throw XPCSessionControlError.invalidCredential }
#if RUST_ONLY_BACKEND
        guard tokenType == "Bearer", accessToken != "fixture-token" else {
            throw XPCSessionControlError.invalidCredential
        }
#else
        if let rustFixtureEndpoint {
            guard Self.rustFixturePort(rustFixtureEndpoint) != nil,
                  tokenType == "Bearer", accessToken == Self.rustFixtureToken, dashboardEngine == .swift else {
                throw XPCSessionControlError.invalidCredential
            }
        }
        if usesRustGitHub {
            guard rustFixtureEndpoint == nil, dashboardEngine == .swift,
                  tokenType == "Bearer", accessToken != Self.rustFixtureToken else {
                throw XPCSessionControlError.invalidCredential
            }
        }
#endif
        if let expiresAt, !expiresAt.timeIntervalSinceReferenceDate.isFinite || expiresAt <= now {
            throw XPCSessionControlError.expired
        }
#if !RUST_ONLY_BACKEND && !RUST_DASHBOARD_FIXTURE
        guard dashboardEngine == .swift else { throw XPCSessionControlError.rejected }
#endif
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        guard (fixtureEndpoint != nil) != (rustFixtureEndpoint != nil) else {
            throw XPCSessionControlError.invalidCredential
        }
#endif
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        if let fixtureEndpoint {
            guard !usesRustGitHub, BackendNativeProbeHTTPTransport.endpoint(fixtureEndpoint) != nil,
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
#if RUST_ONLY_BACKEND
        guard payload.usesRustGitHub == true, payload.rustFixtureEndpoint == nil,
              payload.dashboardEngine == nil || payload.dashboardEngine == "swift" else {
            throw XPCSessionControlError.rejected
        }
#else
        dashboardEngine = payload.dashboardEngine ?? .swift
        rustFixtureEndpoint = payload.rustFixtureEndpoint
        usesRustGitHub = payload.usesRustGitHub == true
#endif
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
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
#if RUST_ONLY_BACKEND
        let dashboardEngine: String?
#else
        let dashboardEngine: BackendXPCDashboardEngine?
#endif
        let rustFixtureEndpoint: URL?
        let usesRustGitHub: Bool?
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        let fixtureEndpoint: URL?
#endif

        init(material: XPCSessionMaterial) {
            accessToken = material.accessToken
            tokenType = material.tokenType
            expiresAt = material.expiresAt
#if RUST_ONLY_BACKEND
            dashboardEngine = nil
            rustFixtureEndpoint = nil
            usesRustGitHub = true
#else
            dashboardEngine = material.dashboardEngine == .swift ? nil : material.dashboardEngine
            rustFixtureEndpoint = material.rustFixtureEndpoint
            usesRustGitHub = material.usesRustGitHub ? true : nil
#endif
#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
            fixtureEndpoint = material.fixtureEndpoint
#endif
        }
    }
}
