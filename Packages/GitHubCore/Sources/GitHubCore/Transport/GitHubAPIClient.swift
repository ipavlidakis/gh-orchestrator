import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

protocol GitHubAPIClient: Sendable {
    func get<Response: Decodable>(_ path: String) async throws -> Response
    func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response
    func rerunWorkflowJob(repository: GitHubRepository, jobID: Int) async throws
}

struct URLSessionGitHubAPIClient: GitHubAPIClient {
    private let transport: any GitHubHTTPTransport
    private let credentialSource: any GitHubCredentialSource
    private let apiBaseURL: URL
    private let graphQLURL: URL
    private let now: @Sendable () -> Date
    private let metricsRecorder: (any GitHubRequestMetricsRecording)?

    init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)?
    ) {
        self.transport = transport
        self.credentialSource = credentialSource
        self.apiBaseURL = apiBaseURL
        self.graphQLURL = graphQLURL
        self.now = now
        self.metricsRecorder = metricsRecorder
    }

    func get<Response: Decodable>(_ path: String) async throws -> Response {
        let request = try authenticatedRequest(url: endpointURL(path: path), method: "GET")
        return try await performREST(request)
    }

    func getPublic<Response: Decodable>(_ path: String) async throws -> Response {
        var request = baseRequest(url: endpointURL(path: path), method: "GET")
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        return try await performREST(request)
    }

    func graphQL<Response: Decodable, Variables: Encodable>(
        query: String,
        variables: Variables?
    ) async throws -> Response {
        let requestBody = GraphQLRequestBody(query: query, variables: variables)
        var request = try authenticatedRequest(url: graphQLURL, method: "POST")

        do {
            request.httpBody = try GitHubJSONCoders.encoder.encode(requestBody)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }

        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let data = try await perform(request)
        let envelope = try decode(
            GraphQLResponseEnvelope<Response>.self,
            from: data,
            using: GitHubJSONCoders.graphQLDecoder
        )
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
        _ = try await perform(request)
    }

    func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await get("/user")
    }

    func pinCredentials() throws -> (client: Self, session: GitHubSession) {
        guard let session = try credentialSource.loadSession() else {
            throw GitHubAPIClientError.missingSession
        }
        return (
            Self(
                transport: transport,
                credentialSource: PinnedCredentials(session: session),
                apiBaseURL: apiBaseURL,
                graphQLURL: graphQLURL,
                now: now,
                metricsRecorder: metricsRecorder
            ),
            session
        )
    }
}

private struct PinnedCredentials: GitHubCredentialSource {
    let session: GitHubSession

    func loadSession() throws -> GitHubSession? { session }
}

extension URLSessionGitHubAPIClient {
    func startDeviceAuthorization(
        configuration: OAuthAppConfiguration
    ) async throws -> GitHubDeviceAuthorization {
        let deviceRequest = GitHubDeviceAuthorizationRequest(
            clientID: configuration.clientID,
            scopes: configuration.scopes
        )
        return try await postOAuthForm(deviceRequest.encodedForm(), to: configuration.deviceCodeURL)
    }

    func pollDeviceAuthorization(
        configuration: OAuthAppConfiguration,
        deviceCode: String,
        interval: Int
    ) async throws -> GitHubDeviceAuthorizationPollResult {
        let pollRequest = GitHubDeviceAccessTokenPollRequest(
            clientID: configuration.clientID,
            deviceCode: deviceCode
        )
        let tokenResponse: GitHubTokenExchangeResponse = try await postOAuthForm(
            pollRequest.encodedForm(),
            to: configuration.accessTokenURL
        )

        if let errorCode = tokenResponse.error?.trimmingCharacters(in: .whitespacesAndNewlines), !errorCode.isEmpty {
            return try pollResult(for: errorCode, response: tokenResponse, fallbackInterval: interval)
        }

        let session = try tokenResponse.session(now: now())
        let request = try authenticatedRequest(url: endpointURL(path: "/user"), method: "GET", session: session)
        let user: GitHubAuthenticatedUser = try await performREST(request)
        return .success(session.withUsername(user.login))
    }

    private func postOAuthForm<Response: Decodable>(_ form: Data, to url: URL) async throws -> Response {
        var request = baseRequest(url: url, method: "POST")
        request.setValue("application/x-www-form-urlencoded; charset=utf-8", forHTTPHeaderField: "Content-Type")
        request.httpBody = form

        let data = try await perform(request, failureContext: "GitHub OAuth token exchange")
        return try decode(Response.self, from: data, using: GitHubJSONCoders.restDecoder)
    }

    private func pollResult(
        for errorCode: String,
        response: GitHubTokenExchangeResponse,
        fallbackInterval: Int
    ) throws -> GitHubDeviceAuthorizationPollResult {
        switch errorCode {
        case "authorization_pending":
            return .pending(nextInterval: max(fallbackInterval, 1))
        case "slow_down":
            let nextInterval = response.interval ?? (fallbackInterval + 5)
            return .pending(nextInterval: max(nextInterval, fallbackInterval + 5))
        case "expired_token", "token_expired":
            throw GitHubDeviceAuthorizationError.expiredToken
        case "access_denied":
            throw GitHubDeviceAuthorizationError.accessDenied(
                description: response.errorDescription,
                documentationURL: response.errorURI
            )
        case "device_flow_disabled":
            throw GitHubDeviceAuthorizationError.deviceFlowDisabled
        case "incorrect_client_credentials":
            throw GitHubDeviceAuthorizationError.incorrectClientCredentials
        case "incorrect_device_code":
            throw GitHubDeviceAuthorizationError.incorrectDeviceCode
        case "unsupported_grant_type":
            throw GitHubDeviceAuthorizationError.unsupportedGrantType
        default:
            throw GitHubDeviceAuthorizationError.authorizationFailed(
                error: errorCode,
                description: response.errorDescription,
                documentationURL: response.errorURI
            )
        }
    }
}

private extension URLSessionGitHubAPIClient {
    func endpointURL(path: String) -> URL {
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

    func authenticatedRequest(url: URL, method: String, session: GitHubSession? = nil) throws -> URLRequest {
        guard let session = try session ?? credentialSource.loadSession() else {
            throw GitHubAPIClientError.missingSession
        }

        var request = baseRequest(url: url, method: method)
        request.setValue(authorizationHeaderValue(for: session), forHTTPHeaderField: "Authorization")
        return request
    }

    func baseRequest(url: URL, method: String) -> URLRequest {
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        return request
    }

    func performREST<Response: Decodable>(_ request: URLRequest) async throws -> Response {
        let data = try await perform(request)
        return try decode(Response.self, from: data, using: GitHubJSONCoders.restDecoder)
    }

    func decode<Response: Decodable>(_ type: Response.Type, from data: Data, using decoder: JSONDecoder) throws -> Response {
        do {
            return try decoder.decode(type, from: data)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }
    }

    func perform(_ request: URLRequest, failureContext: String = "GitHub API request") async throws -> Data {
        let responseData: Data
        let response: URLResponse

        do {
            (responseData, response) = try await transport.data(for: request)
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as URLError where error.code == .cancelled && Task.isCancelled {
            throw CancellationError()
        } catch {
            await recordRequest(request, response: nil, errorMessage: error.localizedDescription)
            throw GitHubAPIClientError.transportFailed(message: error.localizedDescription)
        }

        guard let httpResponse = response as? HTTPURLResponse else {
            let message = "Expected an HTTPURLResponse from GitHub."
            await recordRequest(request, response: nil, errorMessage: message)
            throw GitHubAPIClientError.invalidResponse(message: message)
        }

        await recordRequest(request, response: httpResponse, errorMessage: nil)

        guard (200...299).contains(httpResponse.statusCode) else {
            let message = GitHubAPIErrorMessageFormatter.normalize(data: responseData)
            let fallback = "\(failureContext) failed with status code \(httpResponse.statusCode)."
            throw GitHubAPIClientError.requestFailed(
                statusCode: httpResponse.statusCode,
                message: message.isEmpty ? fallback : message
            )
        }

        return responseData
    }

    func recordRequest(_ request: URLRequest, response: HTTPURLResponse?, errorMessage: String?) async {
        guard let metricsRecorder else {
            return
        }

        await metricsRecorder.record(
            GitHubRequestRecord(
                timestamp: now(),
                method: request.httpMethod ?? "GET",
                endpoint: sanitizedEndpoint(from: request.url),
                statusCode: response?.statusCode,
                rateLimit: response.flatMap(rateLimitStatus(from:)),
                errorMessage: errorMessage
            )
        )
    }

    func sanitizedEndpoint(from url: URL?) -> String {
        guard let url else {
            return "Unknown endpoint"
        }

        return (url.host ?? "") + url.path
    }

    func rateLimitStatus(from response: HTTPURLResponse) -> GitHubRateLimitStatus? {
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

    func integerHeader(_ field: String, in response: HTTPURLResponse) -> Int? {
        response.value(forHTTPHeaderField: field).flatMap(Int.init)
    }

    func authorizationHeaderValue(for session: GitHubSession) -> String {
        let tokenType = session.tokenType.trimmingCharacters(in: .whitespacesAndNewlines)

        if tokenType.caseInsensitiveCompare("bearer") == .orderedSame {
            return "Bearer \(session.accessToken)"
        }

        return "\(tokenType) \(session.accessToken)"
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
