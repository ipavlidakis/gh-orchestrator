import Foundation

/// A collapsed listing and the partial access failures reported with it.
public struct DashboardListing: Equatable, Sendable {
    /// The accessible pull request metadata and verdict for its listed head.
    public struct Row: Equatable, Identifiable, Sendable {
        public let revision: DashboardRevisionReference
        public let title: String
        public let url: URL
        public let authorLogin: String?
        public let isDraft: Bool
        public let createdAt: Date?
        public let updatedAt: Date
        public let reviewStatus: ReviewStatus
        public let mergeable: MergeableState
        /// `.none` denotes a head with no rollup. An unavailable verdict may carry a scoped access warning.
        public let checkRollupState: CheckRollupState

        public var id: String {
            "\(revision.address.repository.normalizedLookupKey)#\(revision.address.number)"
        }

        init(_ snapshot: PullRequestSnapshotItem, revision: DashboardRevisionReference) {
            self.revision = revision
            title = snapshot.title
            url = snapshot.url
            authorLogin = snapshot.authorLogin
            isDraft = snapshot.isDraft
            createdAt = snapshot.createdAt
            updatedAt = snapshot.updatedAt
            reviewStatus = snapshot.reviewStatus
            mergeable = snapshot.mergeable
            checkRollupState = snapshot.checkRollupState
        }
    }

    public let rows: [Row]
    public let accessWarnings: [DashboardAccessWarning]
}
