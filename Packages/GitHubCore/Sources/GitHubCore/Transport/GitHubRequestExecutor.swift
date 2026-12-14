import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct GitHubRequestExecutor: Sendable {
    let transport: any GitHubHTTPTransport
    let now: @Sendable () -> Date
    let metricsRecorder: (any GitHubRequestMetricsRecording)?

    func response<Response: Decodable>(
        for request: URLRequest,
        operation: String,
        failureContext: String = "GitHub API request"
    ) async throws -> Response {
        let payload = try await data(for: request, operation: operation, failureContext: failureContext)
        return try GitHubJSONDecoder().decode(Response.self, from: payload)
    }

    func data(
        for request: URLRequest,
        operation: String,
        failureContext: String = "GitHub API request"
    ) async throws -> Data {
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
            let duration = start?.duration(to: clock.now)
            let message = (error as? URLError).map { "Network request failed (URL error \($0.code.rawValue))." }
                ?? "GitHub transport failed."
            await recordRequest(
                request, operation: operation, duration: duration, decodedResponseBytes: nil,
                response: nil, errorMessage: message
            )
            throw GitHubAPIClientError.transportFailed(message: error.localizedDescription)
        }

        let duration = start?.duration(to: clock.now)
        guard let httpResponse = response as? HTTPURLResponse else {
            let message = "Expected an HTTPURLResponse from GitHub."
            await recordRequest(
                request, operation: operation, duration: duration, decodedResponseBytes: responseData.count,
                response: nil, errorMessage: message
            )
            throw GitHubAPIClientError.invalidResponse(message: message)
        }

        await recordRequest(
            request, operation: operation, duration: duration, decodedResponseBytes: responseData.count,
            response: httpResponse, errorMessage: nil
        )

        guard (200...299).contains(httpResponse.statusCode) else {
            let message = GitHubAPIErrorMessageFormatter().normalize(data: responseData)
            let fallback = "\(failureContext) failed with status code \(httpResponse.statusCode)."
            throw GitHubAPIClientError.requestFailed(
                statusCode: httpResponse.statusCode,
                message: message.isEmpty ? fallback : message
            )
        }

        return responseData
    }

    private func recordRequest(
        _ request: URLRequest,
        operation: String,
        duration: Duration?,
        decodedResponseBytes: Int?,
        response: HTTPURLResponse?,
        errorMessage: String?
    ) async {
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
                errorMessage: errorMessage,
                isAuthenticated: request.value(forHTTPHeaderField: "Authorization") != nil,
                operation: operation,
                transportDuration: duration,
                decodedResponseBytes: decodedResponseBytes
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
