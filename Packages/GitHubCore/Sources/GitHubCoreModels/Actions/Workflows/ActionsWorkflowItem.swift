import Foundation

/// The definition of a GitHub Actions workflow in a repository.
public struct ActionsWorkflowItem: Codable, Equatable, Hashable, Identifiable, Sendable {
    /// The identifier used by GitHub's Actions workflow endpoints.
    public let id: Int
    public let name: String
    /// The workflow definition's path in the repository.
    public let path: String
    /// The workflow's state as reported by GitHub.
    public let state: String
    /// The web page for the workflow, when available.
    public let htmlURL: URL?
    /// The workflow status badge URL, when available.
    public let badgeURL: URL?

    /// Creates a workflow definition with its optional GitHub page and badge links.
    public init(
        id: Int,
        name: String,
        path: String,
        state: String,
        htmlURL: URL? = nil,
        badgeURL: URL? = nil
    ) {
        self.id = id
        self.name = name
        self.path = path
        self.state = state
        self.htmlURL = htmlURL
        self.badgeURL = badgeURL
    }
}
