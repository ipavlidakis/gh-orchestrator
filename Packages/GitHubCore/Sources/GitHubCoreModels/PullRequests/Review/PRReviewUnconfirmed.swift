import Foundation

/// A review may have posted. Retry only the read-only confirmation while the outcome is uncertain.
public struct PRReviewUnconfirmed: LocalizedError, Sendable {
    package let address: PullRequestAddress
    package let request: PRReviewSubmission
    package let knownReviewIDs: Set<String>
    package let credentialGeneration: UInt64
    package let started: Date

    package init(
        address: PullRequestAddress, request: PRReviewSubmission, knownReviewIDs: Set<String>,
        credentialGeneration: UInt64, started: Date
    ) {
        self.address = address
        self.request = request
        self.knownReviewIDs = knownReviewIDs
        self.credentialGeneration = credentialGeneration
        self.started = started
    }

    public var errorDescription: String? {
        "GitHub may have posted this review. Check for the posted review. Your draft is still here."
    }
}
