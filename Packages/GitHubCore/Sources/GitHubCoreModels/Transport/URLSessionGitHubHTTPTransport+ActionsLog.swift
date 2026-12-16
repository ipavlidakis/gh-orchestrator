import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

extension URLSessionGitHubHTTPTransport: ActionsLogHTTPTransport {
    /// Streams a single response through an ephemeral session without redirects or ambient credentials.
    public func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse {
        let (session, responses) = Self.actionsLogSession(limit: limit, disableProxy: false)
        defer { session.invalidateAndCancel() }
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            session.dataTask(with: request).resume()
            return try await Self.firstLogResponse(responses)
        } onCancel: {
            session.invalidateAndCancel()
        }
    }

    /// Starts one bounded request while the host holds its task-admission gate.
    /// The closure must create and resume one task within the supplied session.
    /// Cancel the returned task to invalidate the session if the read retires.
    public static func startBoundedActionsLogResponse(
        limit: Int, start: (URLSession) throws -> Void
    ) throws -> Task<ActionsLogHTTPResponse, Error> {
        let (session, responses) = Self.actionsLogSession(limit: limit, disableProxy: true)
        do {
            try start(session)
        } catch {
            session.invalidateAndCancel()
            throw error
        }
        return Task {
            defer { session.invalidateAndCancel() }
            return try await withTaskCancellationHandler {
                try await Self.firstLogResponse(responses)
            } onCancel: {
                session.invalidateAndCancel()
            }
        }
    }

    private static func actionsLogSession(
        limit: Int, disableProxy: Bool
    ) -> (URLSession, AsyncThrowingStream<ActionsLogHTTPResponse, Error>) {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.timeoutIntervalForRequest = 20
        configuration.timeoutIntervalForResource = 30
        if disableProxy { configuration.connectionProxyDictionary = [:] }
        let (responses, continuation) = AsyncThrowingStream<ActionsLogHTTPResponse, Error>.makeStream()
        let reader = ActionsLogResponseReader(limit: limit, continuation: continuation)
        let session = URLSession(configuration: configuration, delegate: reader, delegateQueue: nil)
        return (session, responses)
    }

    private static func firstLogResponse(
        _ responses: AsyncThrowingStream<ActionsLogHTTPResponse, Error>
    ) async throws -> ActionsLogHTTPResponse {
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
    }
}
