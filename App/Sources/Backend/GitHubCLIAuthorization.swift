#if RUST_BACKEND_FIXTURE_APP || RUST_BACKEND_RUNTIME
import Foundation
import GitHubCoreModels

/// Commits a GitHub CLI token under the account that GitHub returns for it.
/// The signed client is dedicated to one authorization and retired on exit.
struct GitHubCLIAuthorization {
    let client: BackendXPCClient
    let broker: XPCSessionBroker

    /// The fixture supplies its loopback port.
    @MainActor
    func authorize(token: String, port: UInt16? = nil, requiring capability: BackendXPCCapability) async throws -> String {
        let authorization = try await broker.beginAuthorization()
        do {
            let peer = try await client.ready()
            guard peer.capabilities == [capability],
                  let channel = try await client.channel(for: peer) as? BackendXPCMachConnection else {
                throw BackendXPCFailure.unavailable
            }
            let login = try await checkAccount(of: token, port: port, on: peer)
            let session = GitHubSession(accessToken: token, tokenType: "Bearer", username: login)
            try await broker.commitAuthorization(session, using: authorization, isCurrent: { channel.isCurrent })
            await client.shutdown()
            return login
        } catch {
            await client.shutdown()
            await broker.cancelAuthorization(authorization)
            throw error
        }
    }

    private func checkAccount(of token: String, port: UInt16?, on peer: BackendXPCPeer) async throws -> String {
        let check = BackendXPCAccountCheck(accessToken: token, port: port)
        guard case .accountCheck(let result) = try await client.send(.accountCheck(check), on: peer) else {
            throw BackendXPCFailure.invalidMessage
        }
        switch result {
        case .account(let login): return login
        case .rejected: throw BackendXPCFailure.denied
        }
    }
}
#endif
