import Foundation

/// A pull request check or commit status context displayed outside the GitHub Actions job list.
public struct ExternalCheckItem: Codable, Equatable, Hashable, Sendable {
    public let name: String
    /// The check status or commit status state as reported by GitHub.
    public let status: String
    /// The outcome of a completed check run, when supplied.
    public let conclusion: String?
    public let detailsURL: URL?
    /// The check app name or the commit status context description, when supplied.
    public let summary: String?

    /// Creates a check with the state, output, and details GitHub supplied.
    public init(
        name: String,
        status: String,
        conclusion: String? = nil,
        detailsURL: URL? = nil,
        summary: String? = nil
    ) {
        self.name = name
        self.status = status
        self.conclusion = conclusion
        self.detailsURL = detailsURL
        self.summary = summary
    }
}
