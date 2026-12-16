import Foundation

/// Controls retention and recovery for the equivalent reads shared by a `GitHubClient`.
public struct GitHubReadPolicy: Sendable {
    /// Share in-flight reads, revalidate eligible REST responses, and retry once for a wait of up to two seconds.
    public static let standard = Self(
        maximumCachedResponses: 64,
        maximumCachedBytes: 4 * 1024 * 1024,
        cacheLifetime: 600,
        maximumRetryDelay: 2
    )

    /// Share in-flight reads without retaining REST responses or attempting automatic retries.
    public static let sharingOnly = Self(
        maximumCachedResponses: 0, maximumCachedBytes: 0, cacheLifetime: 0, maximumRetryDelay: nil
    )

    package let maximumCachedResponses: Int
    package let maximumCachedBytes: Int
    package let cacheLifetime: TimeInterval
    package let maximumRetryDelay: TimeInterval?

    /// Sets the limits for cached REST bodies and at most one recovery attempt per wire read.
    ///
    /// Set either capacity or the lifetime in seconds to zero to disable retention.
    /// A positive lifetime runs from the last successful validation. Pass `nil` for the
    /// retry delay to disable automatic recovery. The client surfaces longer throttles immediately.
    public init(
        maximumCachedResponses: Int,
        maximumCachedBytes: Int,
        cacheLifetime: TimeInterval,
        maximumRetryDelay: TimeInterval?
    ) {
        self.maximumCachedResponses = max(0, maximumCachedResponses)
        self.maximumCachedBytes = max(0, maximumCachedBytes)
        self.cacheLifetime = cacheLifetime.isFinite ? max(0, cacheLifetime) : 0
        self.maximumRetryDelay = maximumRetryDelay.flatMap { $0.isFinite && $0 >= 0 ? $0 : nil }
    }

    /// The credential partition affected by explicit read invalidation.
    public enum Scope: Hashable, Sendable {
        /// Requests made using the configured credential source.
        case authenticated
        /// Requests made without credentials, such as public release lookup.
        case publicAccess
    }
}
