import Foundation

/// A pull request lifecycle action or comment edit that failed preflight.
public enum PRActionRejection: LocalizedError, Codable, Equatable, Sendable {
    case staleLifecycle
    case unavailableLifecycle
    case unavailableComment
    case staleComment
    case emptyComment

    public var errorDescription: String? {
        switch self {
        case .staleLifecycle: "The pull request changed on GitHub. Review its current state before choosing an action."
        case .unavailableLifecycle: "GitHub no longer allows this action for the current pull request and account."
        case .unavailableComment: "This comment is unavailable or your account can no longer edit it."
        case .staleComment: "This comment changed on GitHub. Compare the current comment with your draft before saving."
        case .emptyComment: "Enter some comment text before saving."
        }
    }
}
