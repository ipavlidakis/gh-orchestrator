import Foundation

/// Confirms the account of a token the app already holds. Only the loopback fixture supplies a port.
struct BackendXPCAccountCheck: Codable, Sendable {
    let accessToken: String
    let port: UInt16?
}

enum BackendXPCAccountCheckResult: Codable, Equatable, Sendable {
    case account(login: String)
    case rejected
}
