/// GitHub's overall review decision for a pull request.
public enum ReviewStatus: String, Codable, CaseIterable, Sendable {
    /// No review decision is available.
    case none
    /// Approval is still required.
    case reviewRequired
    /// The pull request is approved.
    case approved
    /// A review requested changes.
    case changesRequested
}
