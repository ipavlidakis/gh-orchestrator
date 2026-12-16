import GitHubCoreModels
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

package struct GitHubRequestExecutor: Sendable {
    package let transport: any GitHubHTTPTransport
    package let now: @Sendable () -> Date
    package let metricsRecorder: (any GitHubRequestMetricsRecording)?

    package init(
        transport: any GitHubHTTPTransport, now: @escaping @Sendable () -> Date,
        metricsRecorder: (any GitHubRequestMetricsRecording)?
    ) {
        self.transport = transport
        self.now = now
        self.metricsRecorder = metricsRecorder
    }

    package func response<Response: Decodable>(
        for request: URLRequest,
        operation: String,
        failureContext: String = "GitHub API request",
        issuingSession: GitHubRequestRecord.Session? = nil,
        credentialLease: GitHubCredentialSnapshot.Lease? = nil
    ) async throws -> Response {
        let payload = try await data(
            for: request, operation: operation, failureContext: failureContext, issuingSession: issuingSession,
            credentialLease: credentialLease
        )
        return try GitHubJSONDecoder().decode(Response.self, from: payload)
    }

    package func data(
        for request: URLRequest,
        operation: String,
        failureContext: String = "GitHub API request",
        issuingSession: GitHubRequestRecord.Session? = nil,
        credentialLease: GitHubCredentialSnapshot.Lease? = nil
    ) async throws -> Data {
        let response = try await send(
            request, operation: operation, issuingSession: issuingSession, credentialLease: credentialLease
        )
        return try validatedData(from: response, failureContext: failureContext)
    }

    package func send(
        _ request: URLRequest, operation: String, issuingSession: GitHubRequestRecord.Session? = nil,
        credentialLease: GitHubCredentialSnapshot.Lease? = nil
    ) async throws -> Response {
        try Task.checkCancellation()
        try credentialLease?.checkCurrent()
        let responseData: Data
        let response: URLResponse
        let clock = ContinuousClock()
        let start = metricsRecorder.map { _ in clock.now }

        do {
            (responseData, response) = try await transport.data(for: request)
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as URLError where error.code == .cancelled && Task.isCancelled {
            throw CancellationError()
        } catch {
            try credentialLease?.checkCurrent()
            let duration = start?.duration(to: clock.now)
            let message = (error as? URLError).map { "Network request failed (URL error \($0.code.rawValue))." }
                ?? "GitHub transport failed."
            await recordRequest(
                request, operation: operation, duration: duration, decodedResponseBytes: nil,
                response: nil, errorMessage: message, issuingSession: issuingSession
            )
            throw GitHubAPIClientError.transportFailed(message: error.localizedDescription)
        }

        try credentialLease?.checkCurrent()
        let duration = start?.duration(to: clock.now)
        guard let httpResponse = response as? HTTPURLResponse else {
            let message = "Expected an HTTPURLResponse from GitHub."
            await recordRequest(
                request, operation: operation, duration: duration, decodedResponseBytes: responseData.count,
                response: nil, errorMessage: message, issuingSession: issuingSession
            )
            throw GitHubAPIClientError.invalidResponse(message: message)
        }

        await recordRequest(
            request, operation: operation, duration: duration, decodedResponseBytes: responseData.count,
            response: httpResponse, errorMessage: nil, issuingSession: issuingSession
        )

        try Task.checkCancellation()
        try credentialLease?.checkCurrent()
        return Response(data: responseData, http: httpResponse)
    }

    package func validatedData(
        from response: Response,
        graphQL: Bool = false,
        failureContext: String = "GitHub API request"
    ) throws -> Data {
        if let throttle = GitHubRateLimitClassifier().classify(
            response.http, data: response.data, graphQL: graphQL, now: now()
        ) {
            throw GitHubAPIClientError.rateLimited(throttle)
        }
        let status = response.http.statusCode
        guard (200...299).contains(status) else {
            let message = GitHubAPIErrorMessageFormatter().normalize(data: response.data)
            let fallback = "\(failureContext) failed with status code \(status)."
            throw GitHubAPIClientError.requestFailed(
                statusCode: status,
                message: message.isEmpty ? fallback : message
            )
        }

        return response.data
    }

    package struct Response: Sendable {
        package let data: Data
        package let http: HTTPURLResponse
    }

    private func recordRequest(
        _ request: URLRequest,
        operation: String,
        duration: Duration?,
        decodedResponseBytes: Int?,
        response: HTTPURLResponse?,
        errorMessage: String?,
        issuingSession: GitHubRequestRecord.Session?
    ) async {
        guard let metricsRecorder else {
            return
        }
        let isAuthenticated = request.value(forHTTPHeaderField: "Authorization") != nil

        await metricsRecorder.record(
            GitHubRequestRecord(
                timestamp: now(),
                method: request.httpMethod ?? "GET",
                endpoint: sanitizedEndpoint(from: request.url),
                statusCode: response?.statusCode,
                rateLimit: response.flatMap(rateLimitStatus(from:)),
                errorMessage: errorMessage,
                isAuthenticated: isAuthenticated,
                operation: operation,
                transportDuration: duration,
                decodedResponseBytes: decodedResponseBytes,
                issuingSession: isAuthenticated ? (issuingSession ?? .uncommitted) : nil
            )
        )
    }

    private func sanitizedEndpoint(from url: URL?) -> String {
        guard let url else {
            return "Unknown endpoint"
        }

        return (url.host ?? "") + url.path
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
}
