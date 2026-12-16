/// A requested change to the stage or open state of a pull request.
public enum PRLifecycleAction: String, Codable, CaseIterable, Sendable {
    case readyForReview
    case convertToDraft
    case close
    case reopen

    /// Whether a GitHub result shows the requested state.
    public func isApplied(to status: PRLifecycleStatus) -> Bool {
        switch self {
        case .readyForReview: status.state == .open && !status.isDraft
        case .convertToDraft: status.state == .open && status.isDraft
        case .close: status.state == .closed
        case .reopen: status.state == .open
        }
    }

    package var mutation: String {
        switch self {
        case .readyForReview: "markPullRequestReadyForReview"
        case .convertToDraft: "convertPullRequestToDraft"
        case .close: "closePullRequest"
        case .reopen: "reopenPullRequest"
        }
    }
}
