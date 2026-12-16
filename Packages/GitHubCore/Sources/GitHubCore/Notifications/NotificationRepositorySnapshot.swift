import GitHubCoreModels
/// One repository's open pull requests and coverage for the requested signals.
public struct NotificationRepositorySnapshot: Sendable {
    /// Whether a caller can use the result to replace its last complete baseline.
    public enum Coverage: Equatable, Sendable {
        /// Every relevant page was read, including a confirmed empty result.
        case complete
        /// GitHub denied access or concealed the repository.
        case denied
        /// GitHub did not provide enough data to establish a complete result.
        case partial
    }

    public let repository: GitHubRepository
    public let pullRequests: [NotificationPullRequest]
    /// Missing entries are unrequested signals. Only complete entries should replace a baseline.
    public let coverage: [NotificationSignal: Coverage]
}
