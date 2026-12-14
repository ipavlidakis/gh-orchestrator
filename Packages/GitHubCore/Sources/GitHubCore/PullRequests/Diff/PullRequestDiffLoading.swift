/// An interface for reading diff data and updating files or inline comments on a specific revision.
public protocol PullRequestDiffLoading: Sendable {
    /// Loads one page of changed files and the base and head revisions. Pass `nil` for the first page.
    func diffSnapshot(_ address: PullRequestAddress, after: String?) async throws -> PRDiffSnapshot

    /// Loads the pull request node ID and its current base and head commit IDs.
    func diffRevision(_ address: PullRequestAddress) async throws -> PRDiffRevision

    /// Loads a one-based REST page of file patches. GitHub allows up to 30 pages of 100 files.
    func diffPatches(_ address: PullRequestAddress, page: Int) async throws -> [PRDiffPatch]

    /// Updates the viewer's viewed flag for a file after verifying the expected diff revision.
    func setFileViewed(_ address: PullRequestAddress, path: String, viewed: Bool, expected: PRDiffRevision) async throws

    /// Posts a review comment on a line or range after verifying the expected diff revision.
    func addLineComment(_ address: PullRequestAddress, selection: PRDiffLineSelection, body: String, expected: PRDiffRevision) async throws -> PRComment
}
