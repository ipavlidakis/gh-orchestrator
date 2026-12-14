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
    /// The HTTP status, when the transport returned an HTTP response.
    /// GraphQL errors in a successful HTTP response still have that HTTP status.
    public let statusCode: Int?
    /// GitHub's rate-limit counters, when the response supplied them.
    public let rateLimit: GitHubRateLimitStatus?
    /// The transport or response error recorded before an HTTP result could be used.
    public let errorMessage: String?
    /// Indicates whether the request included an authorization header.
    public let isAuthenticated: Bool
    /// The stable GitHubCore operation name, independent of request parameters and pagination.
    public let operation: String?
    /// Elapsed transport time from a monotonic clock, including delivery of the response body.
    public let transportDuration: Duration?
    /// Bytes returned by the transport after content decoding and before model decoding.
    /// This does not measure compressed wire bytes. A failed transfer can have no byte count.
    public let decodedResponseBytes: Int?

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
        self.init(
            id: id, timestamp: timestamp, method: method, endpoint: endpoint,
            statusCode: statusCode, rateLimit: rateLimit, errorMessage: errorMessage,
            isAuthenticated: isAuthenticated, operation: nil, transportDuration: nil, decodedResponseBytes: nil
        )
    }

    /// Creates a diagnostic record with operation, duration, and body size measurements.
    public init(
        id: UUID = UUID(),
        timestamp: Date,
        method: String,
        endpoint: String,
        statusCode: Int?,
        rateLimit: GitHubRateLimitStatus?,
        errorMessage: String?,
        isAuthenticated: Bool = false,
        operation: String?,
        transportDuration: Duration?,
        decodedResponseBytes: Int?
    ) {
        self.id = id
        self.timestamp = timestamp
        self.method = method
        self.endpoint = endpoint
        self.statusCode = statusCode
        self.rateLimit = rateLimit
        self.errorMessage = errorMessage
        self.isAuthenticated = isAuthenticated
        self.operation = operation
        self.transportDuration = transportDuration
        self.decodedResponseBytes = decodedResponseBytes
    }
}
