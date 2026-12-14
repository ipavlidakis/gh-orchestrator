import Foundation

extension PullRequestDetailService {
    /// Sets a Markdown checkbox at a UTF-16 offset after verifying the expected description and edit permission.
    public func setDescriptionTask(_ address: PullRequestAddress, offset: Int, checked: Bool, expectedBody: String) async throws -> PRDescriptionUpdate {
        let current = try await summary(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot edit this pull request description. Check your repository access on GitHub.")
        }
        guard current.body.utf8.elementsEqual(expectedBody.utf8) else {
            throw GitHubAPIClientError.invalidResponse(message: "The description changed on GitHub. Refresh before changing a checkbox.")
        }
        guard PRDescriptionTask.items(in: current.body).contains(where: { $0.offset == offset }) else {
            throw GitHubAPIClientError.invalidResponse(message: "This checkbox could not be matched to the description. Refresh or edit it on GitHub.")
        }
        try Task.checkCancellation()
        let body = (current.body as NSString).replacingCharacters(in: NSRange(location: offset, length: 1), with: checked ? "x" : " ")
        struct Variables: Encodable { let id: String; let body: String }
        struct Result: Decodable { let updatePullRequest: Payload? }
        struct Payload: Decodable { let pullRequest: PRDescriptionUpdate? }
        let result: Result = try await client.graphQL(query: """
        mutation PRDescriptionTask($id: ID!, $body: String!) {
          updatePullRequest(input: {pullRequestId: $id, body: $body}) {
            pullRequest { id body bodyHTML }
          }
        }
        """, variables: Variables(id: id, body: body))
        guard let updated = result.updatePullRequest?.pullRequest, updated.id == id else { throw missingMutation() }
        return updated
    }

    /// Updates the title and description after verifying both original values and the viewer's edit permission.
    public func updateText(_ address: PullRequestAddress, title: String, body: String, expectedTitle: String, expectedBody: String) async throws -> PRTextUpdate {
        guard !title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            throw GitHubAPIClientError.invalidResponse(message: "Enter a pull request title before saving.")
        }
        let current = try await summary(address)
        guard current.viewerCanUpdate == true, let id = current.id else {
            throw GitHubAPIClientError.invalidResponse(message: "You cannot edit this pull request. Check your repository access on GitHub.")
        }
        guard current.title.utf8.elementsEqual(expectedTitle.utf8), current.body.utf8.elementsEqual(expectedBody.utf8) else {
            throw GitHubAPIClientError.invalidResponse(message: "The title or description changed on GitHub. Your draft is preserved; refresh and compare before saving again.")
        }
        try Task.checkCancellation()
        struct Variables: Encodable { let id: String; let title: String; let body: String }
        struct Result: Decodable { let updatePullRequest: Payload? }
        struct Payload: Decodable { let pullRequest: PRTextUpdate? }
        let result: Result = try await client.graphQL(query: """
        mutation PRText($id: ID!, $title: String!, $body: String!) {
          updatePullRequest(input: {pullRequestId: $id, title: $title, body: $body}) {
            pullRequest { id title body bodyHTML }
          }
        }
        """, variables: Variables(id: id, title: title, body: body))
        guard let updated = result.updatePullRequest?.pullRequest, updated.id == id else { throw missingMutation() }
        return updated
    }
}
