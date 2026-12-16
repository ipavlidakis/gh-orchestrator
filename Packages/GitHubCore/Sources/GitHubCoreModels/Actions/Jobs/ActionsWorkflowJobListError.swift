import Foundation

/// An invalid response or request failure while reading the jobs of a workflow.
public enum ActionsWorkflowJobListError: LocalizedError, Equatable, Sendable {
    /// The request failed. The underlying client error is included when available.
    case requestFailed(repository: GitHubRepository, workflowName: String, message: String, underlying: GitHubAPIClientError? = nil)
    /// GitHub returned data that could not be decoded or used by the operation.
    case invalidResponse(repository: GitHubRepository, workflowName: String, message: String)
    /// A user-facing description that identifies the affected request.
    public var errorDescription: String? {
        switch self {
        case .requestFailed(let repository, let workflowName, let message, _):
            return "Failed to load Actions jobs for \(workflowName) in \(repository.fullName): \(message)"
        case .invalidResponse(let repository, let workflowName, let message):
            return "Received an invalid Actions jobs response for \(workflowName) in \(repository.fullName): \(message)"
        }
    }
}
