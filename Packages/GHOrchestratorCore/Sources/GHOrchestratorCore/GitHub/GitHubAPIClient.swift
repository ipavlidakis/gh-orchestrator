import Foundation

public protocol GitHubAPIClient: Sendable {
    func get<Response: Decodable>(_ path: String) async throws -> Response
    func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response
    func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws
    func authenticatedUser() async throws -> GitHubAuthenticatedUser
}

public struct URLSessionGitHubAPIClient: GitHubAPIClient {
    public static let defaultAPIBaseURL = URL(string: "https://api.github.com")!
    public static let defaultGraphQLURL = URL(string: "https://api.github.com/graphql")!

    public let transport: any GitHubHTTPTransport
    public let credentialStore: any GitHubCredentialStore
    public let apiBaseURL: URL
    public let graphQLURL: URL
    public let metricsRecorder: (any GitHubRequestMetricsRecording)?

    public init(
        transport: any GitHubHTTPTransport = URLSessionGitHubHTTPTransport(),
        credentialStore: any GitHubCredentialStore = KeychainGitHubCredentialStore(),
        apiBaseURL: URL = URLSessionGitHubAPIClient.defaultAPIBaseURL,
        graphQLURL: URL = URLSessionGitHubAPIClient.defaultGraphQLURL,
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil
    ) {
        self.transport = transport
        self.credentialStore = credentialStore
        self.apiBaseURL = apiBaseURL
        self.graphQLURL = graphQLURL
        self.metricsRecorder = metricsRecorder
    }

    public func get<Response: Decodable>(_ path: String) async throws -> Response {
        let request = try authenticatedRequest(
            url: endpointURL(path: path),
            method: "GET"
        )

        let data = try await perform(request)

        do {
            return try GitHubJSONCoders.restDecoder.decode(Response.self, from: data)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }
    }

    public func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response {
        let requestBody = GraphQLRequestBody(query: query, variables: variables)
        var request = try authenticatedRequest(
            url: graphQLURL,
            method: "POST"
        )

        do {
            request.httpBody = try GitHubJSONCoders.encoder.encode(requestBody)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }

        request.setValue("application/json", forHTTPHeaderField: "Content-Type")

        let data = try await perform(request)

        let envelope: GraphQLResponseEnvelope<Response>
        do {
            envelope = try GitHubJSONCoders.graphQLDecoder.decode(GraphQLResponseEnvelope<Response>.self, from: data)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }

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

    public func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await get("/user")
    }

    public func rerunWorkflowJob(
        repository: ObservedRepository,
        jobID: Int
    ) async throws {
        var request = try authenticatedRequest(
            url: endpointURL(path: "/repos/\(repository.fullName)/actions/jobs/\(jobID)/rerun"),
            method: "POST"
        )
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")

        _ = try await perform(request)
    }
}

extension URLSessionGitHubAPIClient {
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

    private func authenticatedRequest(
        url: URL,
        method: String
    ) throws -> URLRequest {
        guard let session = try credentialStore.loadSession() else {
            throw GitHubAPIClientError.missingSession
        }

        var request = baseRequest(url: url, method: method)
        request.setValue(
            authorizationHeaderValue(for: session),
            forHTTPHeaderField: "Authorization"
        )
        return request
    }

    private func baseRequest(url: URL, method: String) -> URLRequest {
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        return request
    }

    private func perform(_ request: URLRequest) async throws -> Data {
        let responseData: Data
        let response: URLResponse

        do {
            (responseData, response) = try await transport.data(for: request)
        } catch {
            await recordRequest(
                request,
                response: nil,
                errorMessage: error.localizedDescription
            )
            throw GitHubAPIClientError.transportFailed(message: error.localizedDescription)
        }

        guard let httpResponse = response as? HTTPURLResponse else {
            await recordRequest(
                request,
                response: nil,
                errorMessage: "Expected an HTTPURLResponse from GitHub."
            )
            throw GitHubAPIClientError.invalidResponse(message: "Expected an HTTPURLResponse from GitHub.")
        }

        await recordRequest(
            request,
            response: httpResponse,
            errorMessage: nil
        )

        guard (200...299).contains(httpResponse.statusCode) else {
            let message = GitHubAPIErrorMessageFormatter.normalize(data: responseData)
            throw GitHubAPIClientError.requestFailed(
                statusCode: httpResponse.statusCode,
                message: message.isEmpty ? "GitHub API request failed with status code \(httpResponse.statusCode)." : message
            )
        }

        return responseData
    }

    private func recordRequest(
        _ request: URLRequest,
        response: HTTPURLResponse?,
        errorMessage: String?
    ) async {
        guard let metricsRecorder else {
            return
        }

        await metricsRecorder.record(
            GitHubRequestRecord(
                method: request.httpMethod ?? "GET",
                endpoint: sanitizedEndpoint(from: request.url),
                statusCode: response?.statusCode,
                rateLimit: response.flatMap(rateLimitStatus(from:)),
                errorMessage: errorMessage
            )
        )
    }

    private func sanitizedEndpoint(from url: URL?) -> String {
        guard let url else {
            return "Unknown endpoint"
        }

        let host = url.host ?? "github.com"
        return "\(host)\(url.path)"
    }

    private func rateLimitStatus(from response: HTTPURLResponse) -> GitHubRateLimitStatus? {
        guard
            let limit = integerHeader("x-ratelimit-limit", in: response),
            let remaining = integerHeader("x-ratelimit-remaining", in: response),
            let used = integerHeader("x-ratelimit-used", in: response),
            let reset = integerHeader("x-ratelimit-reset", in: response)
        else {
            return nil
        }

        return GitHubRateLimitStatus(
            limit: limit,
            remaining: remaining,
            used: used,
            resetDate: Date(timeIntervalSince1970: TimeInterval(reset)),
            resource: response.value(forHTTPHeaderField: "x-ratelimit-resource") ?? "unknown"
        )
    }

    private func integerHeader(_ field: String, in response: HTTPURLResponse) -> Int? {
        response.value(forHTTPHeaderField: field).flatMap(Int.init)
    }

    private func authorizationHeaderValue(for session: GitHubSession) -> String {
        let tokenType = session.tokenType.trimmingCharacters(in: .whitespacesAndNewlines)

        if tokenType.caseInsensitiveCompare("bearer") == .orderedSame {
            return "Bearer \(session.accessToken)"
        }

        return "\(tokenType) \(session.accessToken)"
    }
}

public enum GitHubAPIClientError: Error, Equatable, LocalizedError, Sendable {
    case missingSession
    case transportFailed(message: String)
    case requestFailed(statusCode: Int, message: String)
    case graphQLRequestFailed(messages: [String])
    case invalidResponse(message: String)

    public var errorDescription: String? {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return "GitHub transport failed: \(message)"
        case .requestFailed(let statusCode, let message):
            return "GitHub request failed with status code \(statusCode): \(message)"
        case .graphQLRequestFailed(let messages):
            return "GitHub GraphQL request failed: \(messages.joined(separator: " "))"
        case .invalidResponse(let message):
            return "GitHub returned an invalid response: \(message)"
        }
    }
}

extension GitHubAPIClientError {
    var displayMessage: String {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return message
        case .requestFailed(_, let message):
            return message
        case .graphQLRequestFailed(let messages):
            return messages.joined(separator: " ")
        case .invalidResponse(let message):
            return message
        }
    }
}

public protocol GitHubHTTPTransport: Sendable {
    func data(for request: URLRequest) async throws -> (Data, URLResponse)
}

public struct URLSessionGitHubHTTPTransport: GitHubHTTPTransport, @unchecked Sendable {
    public let session: URLSession

    public init(session: URLSession = .shared) {
        self.session = session
    }

    public func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        try await session.data(for: request)
    }
}

private struct GraphQLRequestBody<Variables: Encodable>: Encodable {
    let query: String
    let variables: Variables?
}

private struct GraphQLResponseEnvelope<Response: Decodable>: Decodable {
    let data: Response?
    let errors: [GraphQLError]?
}

private struct GraphQLError: Decodable {
    let message: String
}

private extension GitHubSession {
    func withUsername(_ username: String) -> GitHubSession {
        GitHubSession(
            accessToken: accessToken,
            tokenType: tokenType,
            scopes: scopes,
            refreshToken: refreshToken,
            accessTokenExpirationDate: accessTokenExpirationDate,
            refreshTokenExpirationDate: refreshTokenExpirationDate,
            username: username
        )
    }
}
