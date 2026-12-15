#if RUST_BACKEND_FIXTURE_APP
import Foundation
import GitHubCore

/// Handles the signed fixture's app-side presentation and legacy session commit.
/// The fixture client is dedicated to one authorization and retired on exit.
struct RustOAuthFixtureAuthorization {
    enum ConfigurationError: Error, Equatable {
        case missing
    }

    let client: BackendXPCClient
    let broker: XPCSessionBroker

    @MainActor
    func authorize(
        at endpoint: URL?, onVerifiedPeer: @MainActor (BackendXPCMachConnection) throws -> Void = { _ in },
        showCode: @MainActor (String, URL) -> Void
    ) async throws {
        guard let endpoint else { throw ConfigurationError.missing }
        guard let port = XPCSessionMaterial.rustFixturePort(endpoint) else { throw BackendXPCFailure.invalidMessage }
        let authorization = try await broker.beginAuthorization()
        let attempt = UUID()
        do {
            let peer = try await client.ready()
            guard peer.capabilities == [.rustOAuthFixture],
                  let channel = try await client.channel(for: peer) as? BackendXPCMachConnection else {
                throw BackendXPCFailure.unavailable
            }
            try onVerifiedPeer(channel)
            let initial = try await send(.begin(attempt: attempt, port: port), to: peer)
            guard case .prompt(let code, let verificationURL) = initial else { throw BackendXPCFailure.invalidMessage }
            try Task.checkCancellation()
            showCode(code, verificationURL)
            let credentials = try await resolve(attempt, peer: peer)
            try await broker.commitProvisionalAuthorization(credentials, using: authorization, isCurrent: { channel.isCurrent })
        } catch {
            await client.shutdown()
            await broker.cancelAuthorization(authorization)
            throw error
        }
        await client.shutdown()
    }

    private func resolve(_ attempt: UUID, peer: BackendXPCPeer) async throws -> GitHubCore.GitHubSession {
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
