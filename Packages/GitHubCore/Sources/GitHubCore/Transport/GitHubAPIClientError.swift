import Foundation

/// A GitHub request failure that preserves its HTTP status or GraphQL messages when available.
public enum GitHubAPIClientError: Error, Codable, Equatable, LocalizedError, Sendable {
    /// The credential source has no current session for an authenticated request.
    case missingSession
    /// The transport did not return an HTTP response.
    case transportFailed(message: String)
    /// GitHub returned an unsuccessful HTTP status.
    case requestFailed(statusCode: Int, message: String)
    /// GitHub reported a primary or secondary throttle, including in an HTTP 200 GraphQL response.
    case rateLimited(GitHubRateLimitError)
    /// The GraphQL response included one or more error messages.
    case graphQLRequestFailed(messages: [String])
    /// The client could not decode or use the response.
    case invalidResponse(message: String)

    /// A summary of the failure suitable for display.
    public var errorDescription: String? {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return "GitHub transport failed: \(message)"
        case .requestFailed(let statusCode, let message):
            return "GitHub request failed with status code \(statusCode): \(message)"
        case .rateLimited(let limit):
            return limit.localizedDescription
        case .graphQLRequestFailed(let messages):
            return "GitHub GraphQL request failed: \(messages.joined(separator: " "))"
        case .invalidResponse(let message):
            return "GitHub returned an invalid response: \(message)"
        }
    }

    var displayMessage: String {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return message
        case .requestFailed(_, let message):
            return message
        case .rateLimited(let limit):
            return limit.message
        case .graphQLRequestFailed(let messages):
            return messages.joined(separator: " ")
        case .invalidResponse(let message):
            return message
        }
    }
}
