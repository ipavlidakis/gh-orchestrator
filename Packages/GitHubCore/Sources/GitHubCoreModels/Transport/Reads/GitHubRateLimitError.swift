import Foundation

/// A GitHub primary quota or secondary throttle reported by REST or GraphQL.
public struct GitHubRateLimitError: Error, Equatable, LocalizedError, Sendable {
    /// Which GitHub limit was reported.
    public enum Kind: String, Sendable {
        /// The available quota was exhausted.
        case primary
        /// GitHub is temporarily throttling requests.
        case secondary
    }

    /// The type of limit that prevented the request.
    public let kind: Kind
    /// The HTTP status of the response, which can be 200 for GraphQL.
    public let statusCode: Int
    /// GitHub's rate-limit resource header, when supplied.
    public let resource: String?
    /// The earliest time to try again, based on GitHub's headers or its fallback guidance.
    public let retryAt: Date
    /// The message returned by GitHub, or a fallback if the response supplied none.
    public let message: String

    package init(kind: Kind, statusCode: Int, resource: String?, retryAt: Date, message: String) {
        self.kind = kind
        self.statusCode = statusCode
        self.resource = resource
        self.retryAt = retryAt
        self.message = message
    }

    /// A summary suitable for display.
    public var errorDescription: String? { message }
}
