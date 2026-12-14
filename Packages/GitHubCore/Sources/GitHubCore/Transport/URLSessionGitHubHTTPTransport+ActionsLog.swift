import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

extension URLSessionGitHubHTTPTransport: ActionsLogHTTPTransport {
    /// Streams a single response through an ephemeral session without redirects or ambient credentials.
    public func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.timeoutIntervalForRequest = 20
        configuration.timeoutIntervalForResource = 30
        let (responses, continuation) = AsyncThrowingStream<ActionsLogHTTPResponse, Error>.makeStream()
        let reader = ActionsLogResponseReader(limit: limit, continuation: continuation)
        let session = URLSession(configuration: configuration, delegate: reader, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            session.dataTask(with: request).resume()
            do {
                for try await response in responses {
                    try Task.checkCancellation()
                    return response
                }
                throw CancellationError()
            } catch {
                try Task.checkCancellation()
                throw error
            }
        } onCancel: {
            session.invalidateAndCancel()
        }
    }
}
