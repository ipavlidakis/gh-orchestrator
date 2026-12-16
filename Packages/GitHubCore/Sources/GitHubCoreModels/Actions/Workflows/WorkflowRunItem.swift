import Foundation

/// An execution of a GitHub Actions workflow, with its currently available jobs.
public struct WorkflowRunItem: Codable, Equatable, Hashable, Sendable {
    /// The identifier used by GitHub's Actions workflow run endpoints.
    public let id: Int
    public let name: String
    /// The run state derived from available jobs or the associated check.
    public let status: String
    /// The reported or derived result once the run finishes.
    public let conclusion: String?
    public let detailsURL: URL?
    /// The jobs included in the workflow run.
    public let jobs: [ActionJobItem]

    /// Creates a workflow run and includes any jobs already available for it.
    public init(
        id: Int,
        name: String,
        status: String,
        conclusion: String? = nil,
        detailsURL: URL? = nil,
        jobs: [ActionJobItem] = []
    ) {
        self.id = id
        self.name = name
        self.status = status
        self.conclusion = conclusion
        self.detailsURL = detailsURL
        self.jobs = jobs
    }
}
