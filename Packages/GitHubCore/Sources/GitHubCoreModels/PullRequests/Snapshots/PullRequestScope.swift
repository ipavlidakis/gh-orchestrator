/// The GitHub search scope used to discover open pull requests.
public enum PullRequestScope: String, Codable, CaseIterable, Sendable {
    /// Open pull requests authored by the authenticated viewer.
    case mine
    /// Open pull requests where the authenticated viewer is requested to review.
    case reviewRequested
    /// All open pull requests in the supplied repositories.
    case all
}
