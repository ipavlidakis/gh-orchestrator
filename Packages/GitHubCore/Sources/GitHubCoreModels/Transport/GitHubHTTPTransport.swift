import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Sends prepared HTTP requests on behalf of the library.
public protocol GitHubHTTPTransport: Sendable {
    /// Returns the response bytes and metadata for a single request. Supply bytes ready
    /// for the API client to decode, with any HTTP content encoding already removed.
    func data(for request: URLRequest) async throws -> (Data, URLResponse)
}
