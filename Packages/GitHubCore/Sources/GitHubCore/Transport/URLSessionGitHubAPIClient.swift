import GitHubCoreHTTP
import GitHubCoreModels
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct URLSessionGitHubAPIClient: GitHubAPIClient {
    private let executor: GitHubRequestExecutor
    let reads: GitHubReadCoordinator
    private let credentialSource: any GitHubCredentialSource
    private var pinnedCredentials: GitHubReadCoordinator.Credentials?
    private let apiBaseURL: URL
    private let graphQLURL: URL

    init(
        transport: any GitHubHTTPTransport,
        credentialSource: any GitHubCredentialSource,
        apiBaseURL: URL,
        graphQLURL: URL,
        now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)?,
        readPolicy: GitHubReadPolicy = .sharingOnly,
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        executor = GitHubRequestExecutor(transport: transport, now: now, metricsRecorder: metricsRecorder)
        reads = GitHubReadCoordinator(executor: executor, policy: readPolicy, sleep: sleep)
        self.credentialSource = credentialSource
        self.apiBaseURL = apiBaseURL
        self.graphQLURL = graphQLURL
    }

    func get<Response: Decodable>(_ path: String, operation: String) async throws -> Response {
        let credentials = try await readCredentials()
        let request = authenticatedRequest(url: endpointURL(path: path), method: "GET", session: credentials.session)
        let data = try await reads.data(for: request, operation: operation, kind: .rest, credentials: credentials)
        return try GitHubJSONDecoder().decode(Response.self, from: data)
    }

    func getPublic<Response: Decodable>(_ path: String, operation: String) async throws -> Response {
        var request = baseRequest(url: endpointURL(path: path), method: "GET")
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        let data = try await reads.data(for: request, operation: operation, kind: .rest)
        return try GitHubJSONDecoder().decode(Response.self, from: data)
    }

    func graphQL<Response: Decodable, Variables: Encodable>(
        operation: String,
        query: String,
        variables: Variables?
    ) async throws -> Response {
        let response: (data: Response, errors: [GraphQLError]) = try await graphQL(
            operation: operation, query: query, variables: variables, accepting: { _ in false }
        )
        return response.data
    }

    func graphQL<Response: Decodable, Variables: Encodable>(
        operation: String,
        query: String,
        variables: Variables?,
        accepting: (GraphQLError) -> Bool
    ) async throws -> (data: Response, errors: [GraphQLError]) {
        let credentials = try await readCredentials()
        let request = try graphQLRequest(query: query, variables: variables, session: credentials.session)
        let data = try await reads.data(for: request, operation: operation, kind: .graphQL, credentials: credentials)
        return try graphQLResult(from: data, accepting: accepting)
    }

    func graphQLMutation<Response: Decodable, Variables: Encodable>(
        operation: String,
        query: String,
        variables: Variables?
    ) async throws -> Response {
        try await graphQLMutation(operation: operation, query: query, variables: variables, confirmingWrite: false)
    }

    func graphQLMutation<Response: Decodable, Variables: Encodable>(
        operation: String,
        query: String,
        variables: Variables?,
        confirmingWrite: Bool
    ) async throws -> Response {
        let credentials: GitHubReadCoordinator.Credentials
        if let pinnedCredentials {
            do { try await checkPinnedRead() }
            catch { throw WriteSessionChanged() }
            guard try credentialSource.loadSession() == pinnedCredentials.session else { throw WriteSessionChanged() }
            credentials = pinnedCredentials
        } else {
            credentials = try await readCredentials()
        }
        let request = try graphQLRequest(query: query, variables: variables, session: credentials.session)
        let response = try await executor.send(
            request, operation: operation, issuingSession: credentials.diagnosticSession, credentialLease: credentials.lease
        )
        let data = try executor.validatedData(from: response, graphQL: true)
        let result: (data: Response, errors: [GraphQLError]) = try graphQLResult(
            from: data, confirmingWrite: confirmingWrite, accepting: { _ in false }
        )
        return result.data
    }

    private struct WriteSessionChanged: LocalizedError {
        var errorDescription: String? { "The GitHub session changed. The action was canceled before it was sent." }
    }

    struct GraphQLWriteUnconfirmed: LocalizedError {
        let rejection: GitHubAPIClientError
        var errorDescription: String? { rejection.localizedDescription }
    }

    private func graphQLRequest<Variables: Encodable>(
        query: String, variables: Variables?, session: GitHubSession
    ) throws -> URLRequest {
        let requestBody = GraphQLRequestBody(query: query, variables: variables)
        var request = authenticatedRequest(url: graphQLURL, method: "POST", session: session)

        do {
            let encoder = JSONEncoder()
            encoder.outputFormatting = .sortedKeys
            request.httpBody = try encoder.encode(requestBody)
        } catch {
            throw GitHubAPIClientError.invalidResponse(message: error.localizedDescription)
        }

        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        return request
    }

    private func graphQLResult<Response: Decodable>(
        from data: Data, confirmingWrite: Bool = false, accepting: (GraphQLError) -> Bool
    ) throws -> (data: Response, errors: [GraphQLError]) {
        let envelope = try GitHubJSONDecoder().decode(GraphQLResponseEnvelope<Response>.self, from: data)
        let rejectedErrors = envelope.errors.filter { !accepting($0) }
        if !rejectedErrors.isEmpty {
            let rejection = GitHubAPIClientError.graphQLRequestFailed(messages: rejectedErrors.map(\.message))
            if confirmingWrite, !rejectedErrors.allSatisfy(\.rejectsWrite) {
                throw GraphQLWriteUnconfirmed(rejection: rejection)
            }
            throw rejection
        }

        guard let response = try envelope.data.get() else {
            if !envelope.errors.isEmpty {
                throw GitHubAPIClientError.graphQLRequestFailed(messages: envelope.errors.map(\.message))
            }
            throw GitHubAPIClientError.invalidResponse(message: "The GraphQL response did not include a data payload.")
        }

        return (response, envelope.errors)
    }

    func rerunWorkflowJob(repository: GitHubRepository, jobID: Int) async throws {
        let credentials: GitHubReadCoordinator.Credentials
        if let pinnedCredentials {
            try await reads.checkCurrent(pinnedCredentials.scope, lease: pinnedCredentials.lease)
            guard try credentialSource.loadSession() == pinnedCredentials.session else {
                throw CancellationError()
            }
            credentials = pinnedCredentials
        } else {
            credentials = try await readCredentials()
        }

        var request = authenticatedRequest(
            url: endpointURL(path: "/repos/\(repository.fullName)/actions/jobs/\(jobID)/rerun"),
            method: "POST",
            session: credentials.session
        )
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        _ = try await executor.data(
            for: request, operation: "rerunWorkflowJob", issuingSession: credentials.diagnosticSession,
            credentialLease: credentials.lease
        )
    }

    func readActionsJobLog(repository: GitHubRepository, jobID: Int) async throws -> ActionsJobLog {
        guard let transport = executor.transport as? any ActionsLogHTTPTransport,
              apiBaseURL.scheme?.lowercased() == "https",
              apiBaseURL.user == nil, apiBaseURL.password == nil, apiBaseURL.query == nil else {
            throw ActionsCheckError.logUnavailable
        }
        try await checkCurrentCredentialSession()
        let credentials = try await readCredentials()
        let url = endpointURL(path: "/repos/\(repository.fullName)/actions/jobs/\(jobID)/logs")
        var request = authenticatedRequest(url: url, method: "GET", session: credentials.session)
        request.httpShouldHandleCookies = false
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        return try await ActionsJobLogReader().read(request: request, transport: transport, checkSession: checkCurrentCredentialSession)
    }

    func readCurrentActionsRun<Response: Decodable>(_ path: String) async throws -> Response {
        try await checkCurrentCredentialSession()
        let credentials = try await readCredentials()
        let request = authenticatedRequest(url: endpointURL(path: path), method: "GET", session: credentials.session)
        return try await executor.response(
            for: request, operation: "confirmActionsRetryRun", issuingSession: credentials.diagnosticSession,
            credentialLease: credentials.lease
        )
    }

    func rerunFailedActionsJobs(_ path: String) async throws {
        try await checkCurrentCredentialSession()
        let credentials = try await readCredentials()
        let request = authenticatedRequest(
            url: endpointURL(path: "\(path)/rerun-failed-jobs"), method: "POST", session: credentials.session
        )
        do {
            let response = try await executor.send(
                request, operation: "rerunFailedActionsJobs", issuingSession: credentials.diagnosticSession,
                credentialLease: credentials.lease
            )
            guard response.http.statusCode != 201 else { return }
            _ = try executor.validatedData(from: response)
            throw ActionsCheckError.retryUnconfirmed
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as ActionsCheckError {
            throw error
        } catch let error as GitHubAPIClientError {
            switch error {
            case .rateLimited: throw error
            case .requestFailed(let status, _) where status == 401 || status == 403:
                throw ActionsCheckError.retryNotPermitted
            default: throw ActionsCheckError.retryUnconfirmed
            }
        } catch {
            throw ActionsCheckError.retryUnconfirmed
        }
    }

    func checkCurrentCredentialSession() async throws {
        try Task.checkCancellation()
        try await checkPinnedRead()
        guard let pinnedCredentials, try credentialSource.loadSession() == pinnedCredentials.session else {
            throw CancellationError()
        }
    }

    func authenticatedUser() async throws -> GitHubAuthenticatedUser {
        try await get("/user", operation: "authenticatedUser")
    }

    var deviceFlow: GitHubDeviceFlow {
        GitHubDeviceFlow(executor: executor, authenticatedUser: authenticatedUser(using:))
    }

    private func authenticatedUser(using session: GitHubSession) async throws -> GitHubAuthenticatedUser {
        let request = authenticatedRequest(url: endpointURL(path: "/user"), method: "GET", session: session)
        return try await executor.response(for: request, operation: "authenticatedUser", issuingSession: .uncommitted)
    }

    func pinCredentials() async throws -> (client: Self, generation: UInt64) {
        let credentials = try await readCredentials()
        var client = self
        client.pinnedCredentials = credentials
        return (client, credentials.scope.generation)
    }

    func checkPinnedRead() async throws {
        if let pinnedCredentials {
            try await reads.checkCurrent(pinnedCredentials.scope, lease: pinnedCredentials.lease)
        }
    }

    func invalidateAuthenticatedReads(matching matches: @Sendable (GitHubReadCoordinator.Key) -> Bool) async {
        await reads.invalidateAuthenticatedReads(in: pinnedCredentials?.scope, matching: matches)
    }

    func invalidateReads(in scope: GitHubReadPolicy.Scope) async -> UInt64 {
        await reads.invalidate(scope)
    }

    private func readCredentials() async throws -> GitHubReadCoordinator.Credentials {
        if let pinnedCredentials { return pinnedCredentials }
        return try await reads.pin(credentialSource)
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

    private func authenticatedRequest(url: URL, method: String, session: GitHubSession) -> URLRequest {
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

    private struct GraphQLRequestBody<Variables: Encodable>: Encodable {
        let query: String
        let variables: Variables?
    }

    private struct GraphQLResponseEnvelope<Response: Decodable>: Decodable {
        let data: Result<Response?, GitHubAPIClientError>
        let errors: [GraphQLError]

        private enum CodingKeys: String, CodingKey { case data, errors }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            errors = try (container.decodeIfPresent([GraphQLError].self, forKey: .errors) ?? [])
                .filter { !$0.message.isEmpty }
            do {
                data = .success(try container.decodeIfPresent(Response.self, forKey: .data))
            } catch {
                data = .failure(.invalidResponse(message: error.localizedDescription))
            }
        }
    }

    struct GraphQLError: Decodable {
        let message: String
        let type: String?
        let path: [PathComponent]?

        var rejectsWrite: Bool {
            // An error in a returned field can follow a successful mutation.
            (path?.count ?? 0) <= 1 && ["FORBIDDEN", "UNAUTHORIZED", "INSUFFICIENT_SCOPES", "NOT_FOUND", "UNPROCESSABLE"].contains(type ?? "")
        }

        private enum CodingKeys: String, CodingKey { case message, type, path }

        init(from decoder: any Decoder) throws {
            let container = try decoder.container(keyedBy: CodingKeys.self)
            message = try container.decode(String.self, forKey: .message)
                .trimmingCharacters(in: .whitespacesAndNewlines)
            type = try? container.decode(String.self, forKey: .type)
            path = try? container.decode([PathComponent].self, forKey: .path)
        }

        enum PathComponent: Decodable {
            case field(String)
            case index(Int)

            init(from decoder: any Decoder) throws {
                let container = try decoder.singleValueContainer()
                if let index = try? container.decode(Int.self) {
                    self = .index(index)
                } else {
                    self = .field(try container.decode(String.self))
                }
            }
        }
    }
}
