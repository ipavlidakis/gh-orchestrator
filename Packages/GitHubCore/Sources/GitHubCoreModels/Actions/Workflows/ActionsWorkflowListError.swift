import Foundation

/// An invalid response or request failure while listing repository workflows.
public enum ActionsWorkflowListError: LocalizedError, Equatable, Sendable {
    /// The request failed. The underlying client error is included when available.
    case requestFailed(repository: GitHubRepository, message: String, underlying: GitHubAPIClientError? = nil)
    /// GitHub returned data that could not be decoded or used by the operation.
    case invalidResponse(repository: GitHubRepository, message: String)
    /// A user-facing description that identifies the affected request.
    public var errorDescription: String? {
        switch self {
        case .requestFailed(let repository, let message, _):
            return "Failed to load Actions workflows for \(repository.fullName): \(message)"
        case .invalidResponse(let repository, let message):
            return "Received an invalid Actions workflows response for \(repository.fullName): \(message)"
        }
    }
}
