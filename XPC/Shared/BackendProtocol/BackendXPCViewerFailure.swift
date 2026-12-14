import GitHubCore

enum BackendXPCViewerFailure: Codable, Equatable, Sendable {
    case diffRevisionChanged
    case actionRejected(PRActionRejection)
    case reviewRejected(PRReviewRejection)
    case gitHub(GitHubAPIClientError)
}
