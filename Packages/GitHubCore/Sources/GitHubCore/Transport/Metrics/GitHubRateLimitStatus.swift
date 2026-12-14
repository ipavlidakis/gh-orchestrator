import Foundation

/// The rate-limit counters from a GitHub HTTP response.
public struct GitHubRateLimitStatus: Equatable, Sendable {
    /// The total allowance in the current window.
    public let limit: Int
    /// The unused allowance in the current window.
    public let remaining: Int
    /// The allowance already used.
    public let used: Int
    /// The date and time the current window resets.
    public let resetDate: Date
    /// The GitHub rate-limit bucket that the request used.
    public let resource: String

    /// Creates a value from the supplied counters and reset time.
    public init(
        limit: Int,
        remaining: Int,
        used: Int,
        resetDate: Date,
        resource: String
    ) {
        self.limit = limit
        self.remaining = remaining
        self.used = used
        self.resetDate = resetDate
        self.resource = resource
    }
}
