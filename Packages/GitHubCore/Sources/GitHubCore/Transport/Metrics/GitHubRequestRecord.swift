import Foundation

/// Request metadata for diagnostics. The endpoint omits URL queries.
public struct GitHubRequestRecord: Equatable, Identifiable, Sendable {
    /// The identifier of this diagnostic record.
    public let id: UUID
    /// The time the client recorded the outcome.
    public let timestamp: Date
    /// The HTTP request method.
    public let method: String
    /// The request host and path.
    public let endpoint: String
    /// The HTTP status, when the transport returned a response.
    public let statusCode: Int?
    /// GitHub's rate-limit counters, when the response supplied them.
    public let rateLimit: GitHubRateLimitStatus?
    /// The transport or response error recorded before an HTTP result could be used.
    public let errorMessage: String?
    /// Indicates whether the request included an authorization header.
    public let isAuthenticated: Bool

    /// Creates a diagnostic record with the supplied request metadata.
    public init(
        id: UUID = UUID(),
        timestamp: Date,
        method: String,
        endpoint: String,
        statusCode: Int?,
        rateLimit: GitHubRateLimitStatus?,
        errorMessage: String?,
        isAuthenticated: Bool = false
    ) {
        self.id = id
        self.timestamp = timestamp
        self.method = method
        self.endpoint = endpoint
        self.statusCode = statusCode
        self.rateLimit = rateLimit
        self.errorMessage = errorMessage
        self.isAuthenticated = isAuthenticated
    }
}
