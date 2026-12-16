/// The outcome to submit for a formal pull request review.
public enum PRReviewEvent: String, Codable, CaseIterable, Sendable {
    /// Leave review feedback without a verdict.
    case comment = "COMMENT"
    /// Approve the reviewed commit.
    case approve = "APPROVE"
    /// Request changes and supply a review summary.
    case requestChanges = "REQUEST_CHANGES"

    package var submittedState: String {
        switch self {
        case .comment: "COMMENTED"
        case .approve: "APPROVED"
        case .requestChanges: "CHANGES_REQUESTED"
        }
    }

    package func restriction(state: String, isArchived: Bool?, locked: Bool?, viewerDidAuthor: Bool?, permission: String?) -> PRReviewRejection? {
        guard state == "OPEN" else { return .closed }
        guard isArchived != true else { return .archived }
        guard locked == false || ["WRITE", "MAINTAIN", "ADMIN"].contains(permission ?? "") else { return .locked }
        if self != .comment {
            guard viewerDidAuthor == false else { return viewerDidAuthor == true ? .ownPullRequest : .unknownAuthor }
        }
        return nil
    }
}
