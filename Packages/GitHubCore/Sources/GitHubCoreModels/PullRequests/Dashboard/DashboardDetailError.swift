import Foundation

/// A listed pull request revision no longer authorizes publishing its dashboard details.
public enum DashboardDetailError: String, Codable, LocalizedError, Equatable, Sendable {
    /// GitHub is reporting a different current head.
    case changedHead
    /// The listed row did not include a usable head commit ID.
    case missingHead
    /// The current credential scope differs from the listing's scope.
    case changedSession

    public var errorDescription: String? {
        switch self {
        case .changedHead: "The pull request head changed. Refresh the dashboard and try again."
        case .missingHead: "GitHub did not provide the pull request head. Refresh the dashboard and try again."
        case .changedSession: "The GitHub session changed. Refresh the dashboard and try again."
        }
    }
}
