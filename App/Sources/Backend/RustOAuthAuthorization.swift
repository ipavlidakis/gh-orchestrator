#if RUST_BACKEND_FIXTURE_APP || RUST_BACKEND_RUNTIME
import Foundation
import GitHubCoreModels

/// Handles app-side device code presentation and commits the legacy session.
/// The signed client is dedicated to one authorization and retired on exit.
struct RustOAuthAuthorization {
    enum ConfigurationError: Error, Equatable {
        case missing
    }

    let client: BackendXPCClient
    let broker: XPCSessionBroker

#if RUST_BACKEND_FIXTURE_APP
    @MainActor
    func authorize(
        at endpoint: URL?, onVerifiedPeer: @MainActor (BackendXPCMachConnection) throws -> Void = { _ in },
        showCode: @MainActor (String, URL) -> Void
    ) async throws {
        guard let endpoint else { throw ConfigurationError.missing }
        guard let port = XPCSessionMaterial.rustFixturePort(endpoint) else { throw BackendXPCFailure.invalidMessage }
        _ = try await authorize(
            attempt: UUID(), initial: { .begin(attempt: $0, port: port) }, requiring: .rustOAuthFixture,
            onVerifiedPeer: onVerifiedPeer, showCode: showCode
        )
    }
#endif

#if RUST_BACKEND_RUNTIME
    @MainActor
    func authorizeGitHub(
        configuration: GitHubCoreModels.OAuthAppConfiguration, showCode: @MainActor (String, URL) -> Void
    ) async throws -> GitHubCoreModels.GitHubSession {
        guard configuration.deviceCodeURL.absoluteString == "https://github.com/login/device/code",
              configuration.accessTokenURL.absoluteString == "https://github.com/login/oauth/access_token" else {
            throw BackendXPCFailure.invalidMessage
        }
        return try await authorize(
            attempt: UUID(), initial: { .beginGitHub(attempt: $0, clientID: configuration.clientID, scopes: configuration.scopes) },
            requiring: .rustGitHubOAuth, onVerifiedPeer: { _ in }, showCode: showCode
        )
    }
#endif

    @MainActor
    private func authorize(
        attempt: UUID, initial: (UUID) -> BackendXPCRustOAuthOperation, requiring capability: BackendXPCCapability,
        onVerifiedPeer: @MainActor (BackendXPCMachConnection) throws -> Void, showCode: @MainActor (String, URL) -> Void
    ) async throws -> GitHubCoreModels.GitHubSession {
        try await withVerifiedPeer(requiring: capability) { peer, channel, authorization in
            try onVerifiedPeer(channel)
            let result = try await send(initial(attempt), to: peer)
            guard case .prompt(let code, let verificationURL) = result else { throw BackendXPCFailure.invalidMessage }
            try Task.checkCancellation()
            showCode(code, verificationURL)
            let credentials = try await resolve(attempt, peer: peer)
            try await broker.commitProvisionalAuthorization(credentials, using: authorization, isCurrent: { channel.isCurrent })
            return credentials
        }
    }

    /// Commits a GitHub CLI token under the account that GitHub returns for it. The fixture supplies its loopback port.
    @MainActor
    func authorizeGitHubCLI(token: String, port: UInt16? = nil, requiring capability: BackendXPCCapability) async throws -> String {
        try await withVerifiedPeer(requiring: capability) { peer, channel, authorization in
            guard case .account(let login) = try await send(.verifyAccount(accessToken: token, port: port), to: peer) else {
                throw BackendXPCFailure.invalidMessage
            }
            let session = GitHubCoreModels.GitHubSession(accessToken: token, tokenType: "Bearer", username: login)
            try await broker.commitGitHubCLI(session, using: authorization, isCurrent: { channel.isCurrent })
            return login
        }
    }

    @MainActor
    private func withVerifiedPeer<Value>(
        requiring capability: BackendXPCCapability,
        _ body: @MainActor (BackendXPCPeer, BackendXPCMachConnection, UUID) async throws -> Value
    ) async throws -> Value {
        let authorization = try await broker.beginAuthorization()
        do {
            let peer = try await client.ready()
            guard peer.capabilities == [capability],
                  let channel = try await client.channel(for: peer) as? BackendXPCMachConnection else {
                throw BackendXPCFailure.unavailable
            }
            let value = try await body(peer, channel, authorization)
            await client.shutdown()
            return value
        } catch {
            await client.shutdown()
            await broker.cancelAuthorization(authorization)
            throw error
        }
    }

    private func resolve(_ attempt: UUID, peer: BackendXPCPeer) async throws -> GitHubCoreModels.GitHubSession {
        while true {
            try Task.checkCancellation()
            switch try await send(.advance(attempt: attempt), to: peer) {
            case .wait(let milliseconds):
                try await Task.sleep(for: .milliseconds(Int64(clamping: milliseconds)))
            case .progress:
                continue
            case .ready:
                guard case .session(let session) = try await send(.takeSession(attempt: attempt), to: peer) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return session
            default:
                throw BackendXPCFailure.invalidMessage
            }
        }
    }

    private func send(_ operation: BackendXPCRustOAuthOperation, to peer: BackendXPCPeer) async throws -> BackendXPCRustOAuthResult {
        guard case .rustOAuth(let result) = try await client.send(.rustOAuth(operation), on: peer) else {
            throw BackendXPCFailure.invalidMessage
        }
        switch result {
        case .expired: throw GitHubDeviceAuthorizationError.expiredToken
        case .accessDenied: throw GitHubDeviceAuthorizationError.accessDenied(description: nil, documentationURL: nil)
        case .rejected: throw BackendXPCFailure.denied
        default: return result
        }
    }
}
#endif
