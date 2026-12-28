/// A requested change to the stage, open, archived or locked state of a pull request.
public enum PRLifecycleAction: String, Codable, CaseIterable, Sendable {
    case readyForReview
    case convertToDraft
    case close
    case reopen
    /// Closes the pull request and marks it as archived.
    case archive
    case unarchive
    /// Limits the conversation to people with write access.
    case lock
    case unlock

    /// Whether a GitHub result shows the requested state.
    public func isApplied(to status: PRLifecycleStatus) -> Bool {
        switch self {
        case .readyForReview: status.state == .open && !status.isDraft
        case .convertToDraft: status.state == .open && status.isDraft
        case .close: status.state == .closed
        case .reopen: status.state == .open
        case .archive: status.isArchived == true
        case .unarchive: status.isArchived == false
        case .lock: status.locked == true
        case .unlock: status.locked == false
        }
    }

    package var mutation: String {
        switch self {
        case .readyForReview: "markPullRequestReadyForReview"
        case .convertToDraft: "convertPullRequestToDraft"
        case .close: "closePullRequest"
        case .reopen: "reopenPullRequest"
        case .archive: "archivePullRequest"
        case .unarchive: "unarchivePullRequest"
        case .lock: "lockLockable"
        case .unlock: "unlockLockable"
        }
    }

    /// The name of the mutation input's node ID field.
    package var inputField: String {
        self == .lock || self == .unlock ? "lockableId" : "pullRequestId"
    }

    /// Selects lifecycle fields under `pullRequest`, whatever the payload calls the record.
    package func payload(_ fields: String) -> String {
        switch self {
        case .lock: "pullRequest: lockedRecord { ... on PullRequest { \(fields) } }"
        case .unlock: "pullRequest: unlockedRecord { ... on PullRequest { \(fields) } }"
        default: "pullRequest { \(fields) }"
        }
    }
}
