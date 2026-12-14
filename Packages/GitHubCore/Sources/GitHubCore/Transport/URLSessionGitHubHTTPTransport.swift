import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Adapts a caller-owned URL session to the GitHub HTTP transport interface.
public struct URLSessionGitHubHTTPTransport: GitHubHTTPTransport {
    /// The session that sends requests.
    public let session: URLSession

    /// Creates a transport that uses the supplied session and its configuration.
    public init(session: URLSession) {
        self.session = session
    }

    /// Sends the prepared request through the session.
    public func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        try await session.data(for: request)
    }
}
