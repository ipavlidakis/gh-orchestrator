import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// Optional transport capability for the uncached Actions job log requests.
public protocol ActionsLogHTTPTransport: GitHubHTTPTransport {
    /// Returns at most `limit` decoded body bytes, and never follows a redirect.
    ///
    /// With a zero limit return only headers. For a positive limit read bodies only for
    /// HTTP 200 and mark truncation when more bytes are available. Honor cancellation.
    /// Use no ambient cookies or credentials and do not persist or log requests or responses.
    func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse
}
