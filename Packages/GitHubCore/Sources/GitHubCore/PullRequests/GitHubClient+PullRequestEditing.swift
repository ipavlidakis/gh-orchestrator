import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Sets a Markdown checkbox after verifying the expected description and edit permission.
    ///
    /// Supply the last loaded description and the checkbox's UTF-16 offset in it.
    /// - Returns: The updated Markdown and HTML description from GitHub.
    /// - Throws: ``GitHubAPIClientError`` if the description changed, the offset is invalid,
    ///   or GitHub rejects or fails to confirm the update.
    public func setPullRequestDescriptionTask(
        _ address: PullRequestAddress,
        offset: Int,
        checked: Bool,
        expectedBody: String
    ) async throws -> PRDescriptionUpdate {
        let pinned = try await pinnedForPullRequestWrite()
        let current = try await pinned.pullRequestWritePreflight(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot edit this pull request description. Check your repository access on GitHub.")
        }
        guard let task = PRDescriptionTask.items(in: expectedBody).first(where: { $0.offset == offset }) else {
            throw GitHubAPIClientError.invalidResponse(message: "This checkbox could not be matched to the description. Refresh or edit it on GitHub.")
        }
        let body = task.checked == checked ? expectedBody : (expectedBody as NSString).replacingCharacters(
            in: NSRange(location: offset, length: 1), with: checked ? "x" : " "
        )
        if current.body.utf8.elementsEqual(body.utf8), let html = current.bodyHTML {
            return PRDescriptionUpdate(id: id, body: current.body, bodyHTML: html)
        }
        guard current.body.utf8.elementsEqual(expectedBody.utf8) else {
            throw GitHubAPIClientError.invalidResponse(message: "The description changed on GitHub. Refresh before changing a checkbox.")
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let body: String }
        struct Result: Decodable { let updatePullRequest: Payload? }
        struct Payload: Decodable { let pullRequest: PRDescriptionUpdate? }
        let result: Result = try await pinned.mutatePullRequest(operation: "setPullRequestDescriptionTask", query: """
        mutation PRDescriptionTask($id: ID!, $body: String!) {
          updatePullRequest(input: {pullRequestId: $id, body: $body}) {
            pullRequest { id body bodyHTML }
          }
        }
        """, variables: Variables(id: id, body: body))
        guard let updated = result.updatePullRequest?.pullRequest, updated.id == id else { throw missingPullRequestMutation() }
        return updated
    }

    /// Updates the title and description after verifying the original values and edit permission.
    ///
    /// Supply a nonblank title, the new Markdown description, and both last loaded values.
    /// - Returns: The updated title and Markdown and HTML description from GitHub.
    /// - Throws: ``GitHubAPIClientError`` if the title is blank, the original values changed,
    ///   or GitHub rejects or fails to confirm the update.
    public func updatePullRequestText(
        _ address: PullRequestAddress,
        title: String,
        body: String,
        expectedTitle: String,
        expectedBody: String
    ) async throws -> PRTextUpdate {
        let pinned = try await pinnedForPullRequestWrite()
        guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw GitHubAPIClientError.invalidResponse(message: "Enter a pull request title before saving.")
        }
        let current = try await pinned.pullRequestWritePreflight(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot edit this pull request. Check your repository access on GitHub.")
        }
        if current.title.utf8.elementsEqual(title.utf8), current.body.utf8.elementsEqual(body.utf8), let html = current.bodyHTML {
            return PRTextUpdate(id: id, title: current.title, body: current.body, bodyHTML: html)
        }
        guard current.title.utf8.elementsEqual(expectedTitle.utf8), current.body.utf8.elementsEqual(expectedBody.utf8) else {
            throw GitHubAPIClientError.invalidResponse(message: "The title or description changed on GitHub. Your draft is preserved; refresh and compare before saving again.")
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let title: String; let body: String }
        struct Result: Decodable { let updatePullRequest: Payload? }
        struct Payload: Decodable { let pullRequest: PRTextUpdate? }
        let result: Result = try await pinned.mutatePullRequest(operation: "updatePullRequestText", query: """
        mutation PRText($id: ID!, $title: String!, $body: String!) {
          updatePullRequest(input: {pullRequestId: $id, title: $title, body: $body}) {
            pullRequest { id title body bodyHTML }
          }
        }
        """, variables: Variables(id: id, title: title, body: body))
        guard let updated = result.updatePullRequest?.pullRequest, updated.id == id else { throw missingPullRequestMutation() }
        return updated
    }
}
