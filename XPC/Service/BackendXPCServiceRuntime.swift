import Foundation
import GitHubCore

/// Composes the backend's shared client independently of physical connections.
struct BackendXPCServiceRuntime: BackendXPCFeatureRuntime {
    let client: GitHubClient

    init(
        transport: any GitHubHTTPTransport = URLSessionGitHubHTTPTransport(session: .shared),
        apiBaseURL: URL = URL(string: "https://api.github.com")!,
        graphQLURL: URL = URL(string: "https://api.github.com/graphql")!,
        now: @escaping @Sendable () -> Date = { Date() },
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        client = GitHubClient(
            transport: transport, credentialSource: CredentialSource(), apiBaseURL: apiBaseURL, graphQLURL: graphQLURL,
            now: now, metricsRecorder: metricsRecorder, readPolicy: .standard
        )
    }

    func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
        switch operation {
        case .repositories(after: nil):
            let repositories = try await client.listRepositories().map { repository in
                BackendXPCRepository(
                    owner: repository.owner, name: repository.name,
                    url: URL(string: "https://github.com")!.appending(path: repository.fullName)
                )
            }
            return .repositories(.init(items: repositories, next: nil))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        throw BackendXPCFailure.unavailable
    }

    func refresh(
        _ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        throw BackendXPCFailure.unavailable
    }

    func retireAccount(_ account: UUID) async {
        await client.retireAuthenticatedSession(cacheIdentity: account)
    }

    private struct CredentialSource: GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            try BackendXPCSessionContext.current?.loadSession()
        }

        func loadCredentialSnapshot() throws -> GitHubCredentialSnapshot? {
            try BackendXPCSessionContext.current?.snapshot()
        }
    }
}
