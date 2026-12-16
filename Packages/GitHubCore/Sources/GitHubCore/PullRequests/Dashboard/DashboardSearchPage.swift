import GitHubCoreModels
import Foundation

/// Decoded inputs for the fixture dashboard projector. The host retains the GraphQL values and credential lease.
@_spi(DashboardInterop)
public struct DashboardSearchPage {
    /// Inputs for one search position, including null rows and accepted GraphQL error paths.
    public struct Row {
        let node: PullRequestSearchResponseDTO.SearchNodeDTO?
        let repository: GitHubRepository?
        public let isForbidden: Bool
        public let isHeadWithheld: Bool
        public let areChecksWithheld: Bool

        public var isNull: Bool { node == nil }
        public var isPullRequest: Bool { node?.typename == "PullRequest" }
        public var repositoryKey: String? { repository?.normalizedLookupKey }
        public var number: Int? { node?.number }
        public var hasRequiredFields: Bool {
            node?.title != nil && node?.url != nil && node?.isDraft != nil && node?.updatedAt != nil
        }
        public var head: String? { node?.headRefOid }
        public var reviewDecision: String? { node?.reviewDecision }
        public var mergeable: String? { node?.mergeable }
        public var commitOID: String? { commit?.oid }
        public var rollupIsAbsent: Bool {
            if case .absent? = commit?.rollup { return true }
            return false
        }
        public var rollupState: String? {
            if case .reported(let state)? = commit?.rollup { return state }
            return nil
        }

        private var commit: DashboardCommitConnection.Commit? {
            guard let last = node?.commits?.nodes?.last else { return nil }
            return last?.commit
        }

        var address: PullRequestAddress? {
            guard isPullRequest, let repository, let number else { return nil }
            return PullRequestAddress(repository: repository, number: number)
        }
    }

    /// The projector's domain values for a retained row. The host reattaches immutable data and issues the revision.
    public struct Selection {
        let index: Int
        let retainHead: Bool
        let review: ReviewStatus
        let mergeable: MergeableState
        let checks: CheckRollupState

        public init(index: Int, retainHead: Bool, review: ReviewStatus, mergeable: MergeableState, checks: CheckRollupState) {
            self.index = index
            self.retainHead = retainHead
            self.review = review
            self.mergeable = mergeable
            self.checks = checks
        }
    }

    public let rows: [Row]
    public let issueCount: Int
    public let hasNextPage: Bool
    public let endCursor: String?
    public let hasOutOfBoundsDenial: Bool
}
