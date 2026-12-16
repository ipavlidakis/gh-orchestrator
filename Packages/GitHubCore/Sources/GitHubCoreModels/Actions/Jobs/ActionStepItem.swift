import Foundation

/// A step reported by a GitHub Actions job.
public struct ActionStepItem: Codable, Equatable, Hashable, Sendable {
    /// The position GitHub assigns to the step in its job.
    public let number: Int
    public let name: String
    /// The step status as reported by GitHub.
    public let status: String
    /// The step's outcome, when GitHub has reported one.
    public let conclusion: String?
    public let startedAt: Date?
    public let completedAt: Date?
    /// The link to the step's logs, or the job page when a step link is unavailable.
    public let detailsURL: URL?

    /// Creates a step with its position, state, and optional timing and log link.
    public init(
        number: Int,
        name: String,
        status: String,
        conclusion: String? = nil,
        startedAt: Date? = nil,
        completedAt: Date? = nil,
        detailsURL: URL? = nil
    ) {
        self.number = number
        self.name = name
        self.status = status
        self.conclusion = conclusion
        self.startedAt = startedAt
        self.completedAt = completedAt
        self.detailsURL = detailsURL
    }
}
