/// An interface for reading and updating a pull request's summary, conversation, and review state.
public protocol PullRequestDetailLoading: Sendable {
    /// Loads pull request details and a page of head-commit checks. Pass `nil` for the first page.
    func summary(_ address: PullRequestAddress, checksAfter: String?) async throws -> PRSummary

    /// Loads a page of GitHub timeline items. Pass `nil` for the first page.
    func activity(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRActivity>

    /// Loads a page of inline review threads with their first page of comments.
    func threads(_ address: PullRequestAddress, after: String?) async throws -> PRConnection<PRThread>

    /// Loads a page of comments in the review thread identified by its GraphQL node ID.
    func replies(threadID: String, after: String?) async throws -> PRConnection<PRComment>

    /// Posts a top-level conversation comment addressed by the pull request's GraphQL node ID.
    func addComment(pullRequestID: String, body: String) async throws -> PRComment

    /// Posts a reply to the inline review thread identified by its GraphQL node ID.
    func reply(threadID: String, body: String) async throws -> PRComment

    /// Deletes an issue or review comment after confirming the viewer authored it and has permission.
    func deleteComment(commentID: String) async throws

    /// Resolves or reopens an inline review thread and returns its updated permissions.
    func setResolved(threadID: String, resolved: Bool) async throws -> PRThreadResolution

    /// Adds or removes the viewer's reaction and returns the subject's updated reaction counts.
    func setReaction(subjectID: String, content: PRReactionContent, added: Bool) async throws -> PRReactionSubject

    /// Sets a Markdown checkbox at a UTF-16 offset after verifying the expected description and edit permission.
    func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate

    /// Updates the title and description after verifying both original values and the viewer's edit permission.
    func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate

    /// Searches users assignable in the pull request's repository and returns one page of results.
    func reviewers(_ address: PullRequestAddress, query: String, after: String?) async throws -> PRConnection<PRReviewer>

    /// Adds individual review requests while preserving existing user and team requests.
    func requestReviewers(_ address: PullRequestAddress, userIDs: [String]) async throws -> PRReviewersUpdate

    /// Merges the pull request or changes auto-merge after rechecking the expected refs and viewer permissions.
    func merge(_ address: PullRequestAddress, request: PRMergeRequest) async throws -> PRMergeUpdate
}
