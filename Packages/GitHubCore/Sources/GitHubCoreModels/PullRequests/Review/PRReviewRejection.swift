import Foundation

/// A formal review that failed a local or fresh GitHub preflight before dispatch.
public enum PRReviewRejection: LocalizedError, Codable, Equatable, Sendable {
    case invalidContent
    case staleRevision
    case closed
    case archived
    case locked
    case ownPullRequest
    case unknownAuthor

    public var errorDescription: String? {
        switch self {
        case .invalidContent: "Add the required review text or line comments before submitting."
        case .staleRevision: "The base or head commit changed on GitHub. Refresh and review the current changes."
        case .closed: "This pull request is closed."
        case .archived: "This pull request is archived."
        case .locked: "GitHub restricts reviews on this locked pull request."
        case .ownPullRequest: "You can leave a comment on your own pull request."
        case .unknownAuthor: "GitHub could not confirm whether you authored this pull request."
        }
    }
}
