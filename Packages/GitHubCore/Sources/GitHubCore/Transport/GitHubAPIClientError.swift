import Foundation

public enum GitHubAPIClientError: Error, Equatable, LocalizedError, Sendable {
    case missingSession
    case transportFailed(message: String)
    case requestFailed(statusCode: Int, message: String)
    case graphQLRequestFailed(messages: [String])
    case invalidResponse(message: String)

    public var errorDescription: String? {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return "GitHub transport failed: \(message)"
        case .requestFailed(let statusCode, let message):
            return "GitHub request failed with status code \(statusCode): \(message)"
        case .graphQLRequestFailed(let messages):
            return "GitHub GraphQL request failed: \(messages.joined(separator: " "))"
        case .invalidResponse(let message):
            return "GitHub returned an invalid response: \(message)"
        }
    }
}

extension GitHubAPIClientError {
    var displayMessage: String {
        switch self {
        case .missingSession:
            return "No GitHub session is available."
        case .transportFailed(let message):
            return message
        case .requestFailed(_, let message):
            return message
        case .graphQLRequestFailed(let messages):
            return messages.joined(separator: " ")
        case .invalidResponse(let message):
            return message
        }
    }
}
