/// GitHub's current lifecycle state and viewer capabilities for a pull request.
public struct PRLifecycleStatus: Codable, Equatable, Sendable {
    /// The open, closed, or merged state of a pull request.
    public enum State: String, Codable, Equatable, Sendable {
        case open = "OPEN"
        case closed = "CLOSED"
        case merged = "MERGED"
    }

    public let id: String
    public let state: State
    public let isDraft: Bool
    let isArchived: Bool?
    let locked: Bool?
    let viewerDidAuthor: Bool?
    let viewerCanClose: Bool?
    let viewerCanReopen: Bool?
    let repository: PRMergeRepository?
    let autoMergeRequest: PRAutoMergeRequest?

    /// Checks the loaded state and permissions. GitHub evaluates any additional rules on dispatch.
    public func permits(_ action: PRLifecycleAction) -> Bool {
        guard !action.isApplied(to: self) else { return false }
        let canTriage = repository?.canWrite == true || repository?.viewerPermission == "TRIAGE"
        if action == .unarchive { return isArchived == true && canTriage }
        guard isArchived == false else { return false }
        switch action {
        case .readyForReview, .convertToDraft:
            return state == .open && (viewerDidAuthor == true || repository?.canWrite == true)
        case .close: return state == .open && viewerCanClose == true
        case .reopen: return state == .closed && viewerCanReopen == true
        case .archive: return state != .merged && canTriage
        case .lock, .unlock: return locked != nil && repository?.canWrite == true
        case .unarchive: return false
        }
    }

    /// Compares the state bound to a confirmation with the latest result.
    public func hasSameState(as other: Self) -> Bool {
        id == other.id && state == other.state && isDraft == other.isDraft
    }

    package static let fields = """
    id state isDraft isArchived locked viewerDidAuthor viewerCanClose viewerCanReopen
    repository { mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed viewerPermission }
    autoMergeRequest { mergeMethod }
    """
}
