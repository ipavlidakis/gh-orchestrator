import Foundation

/// A review may have posted. Retry only the read-only confirmation while the outcome is uncertain.
public struct PRReviewUnconfirmed: LocalizedError, Sendable {
    let address: PullRequestAddress
    let request: PRReviewSubmission
    let knownReviewIDs: Set<String>
    let credentialGeneration: UInt64
    let started: Date

    public var errorDescription: String? {
        "GitHub may have posted this review. Check for the posted review. Your draft is still here."
    }
}
