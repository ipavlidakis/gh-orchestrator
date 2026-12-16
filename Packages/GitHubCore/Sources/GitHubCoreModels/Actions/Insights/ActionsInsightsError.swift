import Foundation

/// An invalid response or request failure while loading Actions insights.
public enum ActionsInsightsError: LocalizedError, Equatable, Sendable {
    /// The request failed. The underlying client error is included when available.
    case requestFailed(repository: GitHubRepository, workflowName: String, message: String, underlying: GitHubAPIClientError? = nil)
    /// GitHub returned data that could not be decoded or used by the operation.
    case invalidResponse(repository: GitHubRepository, workflowName: String, message: String)
    /// A user-facing description that identifies the affected request.
    public var errorDescription: String? {
        switch self {
        case .requestFailed(let repository, let workflowName, let message, _):
            return "Failed to load Actions insights for \(workflowName) in \(repository.fullName): \(message)"
        case .invalidResponse(let repository, let workflowName, let message):
            return "Received invalid Actions insights data for \(workflowName) in \(repository.fullName): \(message)"
        }
    }
}
