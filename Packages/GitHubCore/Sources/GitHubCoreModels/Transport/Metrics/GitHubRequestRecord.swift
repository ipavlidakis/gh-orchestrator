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

    private let issuingSession: Session?

    /// Whether this record still belongs in current-session diagnostics.
    ///
    /// Public and caller-created records remain eligible. Authenticated records from this client
    /// become ineligible on session replacement or sign-out. Account lookup during OAuth uses
    /// an uncommitted session. Recheck this value when publishing a record after an actor hop.
    public var isFromCurrentSession: Bool { issuingSession?.isCurrent ?? true }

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
        self.init(
            id: id, timestamp: timestamp, method: method, endpoint: endpoint,
            statusCode: statusCode, rateLimit: rateLimit, errorMessage: errorMessage,
            isAuthenticated: isAuthenticated, operation: operation, transportDuration: transportDuration,
            decodedResponseBytes: decodedResponseBytes, issuingSession: nil
        )
    }

    package init(
        id: UUID = UUID(),
        timestamp: Date,
        method: String,
        endpoint: String,
        statusCode: Int?,
        rateLimit: GitHubRateLimitStatus?,
        errorMessage: String?,
        isAuthenticated: Bool,
        operation: String?,
        transportDuration: Duration?,
        decodedResponseBytes: Int?,
        issuingSession: Session?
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
        self.issuingSession = issuingSession
    }

    /// Carries only record eligibility across the coordinator, executor and recorder.
    package final class Session: @unchecked Sendable, Equatable {
        package static let uncommitted = Session(current: false)

        private let lock = NSLock()
        private var current: Bool

        package init(current: Bool = true) {
            self.current = current
        }

        var isCurrent: Bool { lock.withLock { current } }

        package func retire() {
            lock.withLock { current = false }
        }

        package static func == (lhs: Session, rhs: Session) -> Bool {
            lhs === rhs
        }
    }
}
