import Foundation

/// A job reported by a GitHub Actions workflow run, including its available steps.
public struct ActionJobItem: Codable, Equatable, Hashable, Sendable {
    /// The identifier used by GitHub's Actions job endpoints.
    public let id: Int
    public let name: String
    /// The job status as reported by GitHub.
    public let status: String
    /// The job's outcome, when GitHub has reported one.
    public let conclusion: String?
    public let createdAt: Date?
    public let startedAt: Date?
    public let completedAt: Date?
    /// The GitHub page for the job and its logs, when available.
    public let detailsURL: URL?
    /// The steps included in the GitHub job response.
    public let steps: [ActionStepItem]

    /// Creates a job from its GitHub identifier, state, and available timestamps and steps.
    public init(
        id: Int,
        name: String,
        status: String,
        conclusion: String? = nil,
        createdAt: Date? = nil,
        startedAt: Date? = nil,
        completedAt: Date? = nil,
        detailsURL: URL? = nil,
        steps: [ActionStepItem] = []
    ) {
        self.id = id
        self.name = name
        self.status = status
        self.conclusion = conclusion
        self.createdAt = createdAt
        self.startedAt = startedAt
        self.completedAt = completedAt
        self.detailsURL = detailsURL
        self.steps = steps
    }
}
