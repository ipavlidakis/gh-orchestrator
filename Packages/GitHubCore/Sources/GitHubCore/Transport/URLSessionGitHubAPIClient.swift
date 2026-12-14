import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct URLSessionGitHubAPIClient: GitHubAPIClient {
    private let executor: GitHubRequestExecutor
    private var credentialSource: any GitHubCredentialSource
    private let apiBaseURL: URL
    private let graphQLURL: URL

    init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)?
    ) {
        executor = GitHubRequestExecutor(transport: transport, now: now, metricsRecorder: metricsRecorder)
        self.credentialSource = credentialSource
        self.apiBaseURL = apiBaseURL
        self.graphQLURL = graphQLURL
    }

    func get<Response: Decodable>(_ path: String) async throws -> Response {
        let request = try authenticatedRequest(url: endpointURL(path: path), method: "GET")
        return try await executor.response(for: request)
    }

    func getPublic<Response: Decodable>(_ path: String) async throws -> Response {
        var request = baseRequest(url: endpointURL(path: path), method: "GET")
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        return try await executor.response(for: request)
    }

    func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response {
        let requestBody = GraphQLRequestBody(query: query, variables: variables)
        var request = try authenticatedRequest(url: graphQLURL, method: "POST")

        do {
            request.httpBody = try JSONEncoder().encode(requestBody)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }

        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let envelope: GraphQLResponseEnvelope<Response> = try await executor.response(for: request)
        let messages = envelope.errors?
            .map(\.message)
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty } ?? []

        if !messages.isEmpty {
            throw GitHubAPIClientError.graphQLRequestFailed(messages: messages)
        }

        guard let response = envelope.data else {
            throw GitHubAPIClientError.invalidResponse(message: "The GraphQL response did not include a data payload.")
        }

        return response
    }

    func rerunWorkflowJob(repository: GitHubRepository, jobID: Int) async throws {
        var request = try authenticatedRequest(
            url: endpointURL(path: "/repos/\(repository.fullName)/actions/jobs/\(jobID)/rerun"),
            method: "POST"
        )
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        _ = try await executor.data(for: request)
    }

    func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await get("/user")
    }

    var deviceFlow: GitHubDeviceFlow {
        GitHubDeviceFlow(executor: executor, authenticatedUser: authenticatedUser(using:))
    }

    private func authenticatedUser(using session: GitHubSession) async throws -> GitHubAuthenticatedUser {
        let request = try authenticatedRequest(url: endpointURL(path: "/user"), method: "GET", session: session)
        return try await executor.response(for: request)
    }

    func pinCredentials() throws -> (client: Self, session: GitHubSession) {
        guard let session = try credentialSource.loadSession() else {
            throw GitHubAPIClientError.missingSession
        }
        var client = self
        client.credentialSource = PinnedCredentials(session: session)
        return (client, session)
    }

    private func endpointURL(path: String) -> URL {
        let normalizedPath = path.hasPrefix("/") ? String(path.dropFirst()) : path
        guard let queryStartIndex = normalizedPath.firstIndex(of: "?") else {
            return apiBaseURL.appendingPathComponent(normalizedPath)
        }

        let pathComponent = String(normalizedPath[..<queryStartIndex])
        let query = String(normalizedPath[normalizedPath.index(after: queryStartIndex)...])
        let url = apiBaseURL.appendingPathComponent(pathComponent)

        guard var components = URLComponents(url: url, resolvingAgainstBaseURL: false) else {
            return url
        }

        components.percentEncodedQuery = query
        return components.url ?? url
    }

    private func authenticatedRequest(url: URL, method: String, session: GitHubSession? = nil) throws -> URLRequest {
        guard let session = try session ?? credentialSource.loadSession() else {
            throw GitHubAPIClientError.missingSession
        }

        var request = baseRequest(url: url, method: method)
        request.setValue(authorizationHeaderValue(for: session), forHTTPHeaderField: "Authorization")
        return request
    }

    private func baseRequest(url: URL, method: String) -> URLRequest {
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        return request
    }

    private func authorizationHeaderValue(for session: GitHubSession) -> String {
        let tokenType = session.tokenType.trimmingCharacters(in: .whitespacesAndNewlines)

        if tokenType.caseInsensitiveCompare("bearer") == .orderedSame {
            return "Bearer \(session.accessToken)"
        }

        return "\(tokenType) \(session.accessToken)"
    }

    private struct PinnedCredentials: GitHubCredentialSource {
        let session: GitHubSession

        func loadSession() throws -> GitHubSession? { session }
    }

    private struct GraphQLRequestBody<Variables: Encodable>: Encodable {
        let query: String
        let variables: Variables?
    }

    private struct GraphQLResponseEnvelope<Response: Decodable>: Decodable {
        let data: Response?
        let errors: [GraphQLError]?

        struct GraphQLError: Decodable {
            let message: String
        }
    }
}
