import GitHubCore

protocol PullRequestLifecycleEditing: Sendable {
    func lifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus
    func updateLifecycle(_ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus) async throws -> PRLifecycleStatus
    func comment(_ target: PRCommentTarget) async throws -> PRComment
    func updateComment(_ target: PRCommentTarget, body: String, expected: PRCommentVersion) async throws -> PRComment
}

extension GitHubCorePullRequestDetailService: PullRequestLifecycleEditing {
    func lifecycleStatus(_ address: PullRequestAddress) async throws -> PRLifecycleStatus {
        try await client.pullRequestLifecycleStatus(address)
    }

    func updateLifecycle(_ address: PullRequestAddress, action: PRLifecycleAction, expected: PRLifecycleStatus) async throws -> PRLifecycleStatus {
        try await client.updatePullRequestLifecycle(address, action: action, expected: expected)
    }

    func comment(_ target: PRCommentTarget) async throws -> PRComment {
        try await client.pullRequestComment(target)
    }

    func updateComment(_ target: PRCommentTarget, body: String, expected: PRCommentVersion) async throws -> PRComment {
        try await client.updatePullRequestComment(target, body: body, expected: expected)
    }
}
