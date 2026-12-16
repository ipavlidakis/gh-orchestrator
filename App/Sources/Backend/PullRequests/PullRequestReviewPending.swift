import Foundation
import GitHubCoreModels

/// The read-only confirmation for a review whose write may have succeeded.
enum PullRequestReviewPending: LocalizedError, Sendable {
    case inProcess(PRReviewUnconfirmed)
    case xpc(address: PullRequestAddress, command: UUID)

    var errorDescription: String? {
        switch self {
        case .inProcess(let attempt): attempt.errorDescription
        case .xpc: "GitHub may have posted this review. Check for the posted review. Your draft is still here."
        }
    }
}
