import GitHubCoreModels

protocol PullRequestLifecycleEditing: Sendable {
    func lifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus
    func updateLifecycle(_ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus) async throws -> PRLifecycleStatus
    func comment(_ target: PRCommentTarget) async throws -> PRComment
    func updateComment(_ target: PRCommentTarget, body: String, expected: PRCommentVersion) async throws -> PRComment
}
