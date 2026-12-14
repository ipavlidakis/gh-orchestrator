import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Sends prepared HTTP requests on behalf of the library.
public protocol GitHubHTTPTransport: Sendable {
    /// Returns the response bytes and metadata for a single request.
    func data(for request: URLRequest) async throws -> (Data, URLResponse)
}
