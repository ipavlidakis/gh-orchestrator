import Foundation

/// The outcome of a device authorization poll.
public enum GitHubDeviceAuthorizationPollResult: Equatable, Sendable {
    /// The user has yet to complete sign-in. Wait at least the supplied number of seconds before retrying.
    case pending(nextInterval: Int)
    /// GitHub confirmed the sign-in and returned a session for the caller to store.
    case success(GitHubSession)
}
