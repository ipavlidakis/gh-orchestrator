import Foundation
import GitHubCore

enum BackendXPCRustOAuthOperation: Codable, Sendable {
    case begin(attempt: UUID, port: UInt16)
    case beginGitHub(attempt: UUID, clientID: String, scopes: [String])
    case advance(attempt: UUID)
    case takeSession(attempt: UUID)
    case retire(attempt: UUID)
}

enum BackendXPCRustOAuthResult: Codable, Equatable, Sendable {
    case prompt(code: String, verificationURL: URL)
    case wait(milliseconds: UInt64)
    case progress
    case ready
    // This result is sent only in a sealed takeSession reply on the dedicated fixture peer.
    case session(GitHubCore.GitHubSession)
    case expired
    case accessDenied
    case rejected
}
