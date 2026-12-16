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

        /// Creates a collapsed row for a revision issued by the backend returning the listing.
        public init(
            revision: DashboardRevisionReference,
            title: String,
            url: URL,
            authorLogin: String? = nil,
            isDraft: Bool,
            createdAt: Date? = nil,
            updatedAt: Date,
            reviewStatus: ReviewStatus,
            mergeable: MergeableState,
            checkRollupState: CheckRollupState
        ) {
            self.revision = revision
            self.title = title
            self.url = url
            self.authorLogin = authorLogin
            self.isDraft = isDraft
            self.createdAt = createdAt
            self.updatedAt = updatedAt
            self.reviewStatus = reviewStatus
            self.mergeable = mergeable
            self.checkRollupState = checkRollupState
        }

        package init(_ snapshot: PullRequestSnapshotItem, revision: DashboardRevisionReference) {
            self.init(
                revision: revision, title: snapshot.title, url: snapshot.url, authorLogin: snapshot.authorLogin,
                isDraft: snapshot.isDraft, createdAt: snapshot.createdAt, updatedAt: snapshot.updatedAt,
                reviewStatus: snapshot.reviewStatus, mergeable: snapshot.mergeable, checkRollupState: snapshot.checkRollupState
            )
        }
    }

    public let rows: [Row]
    public let accessWarnings: [DashboardAccessWarning]

    /// Creates a listing with one row per accessible pull request and any scoped access warnings.
    public init(rows: [Row], accessWarnings: [DashboardAccessWarning]) {
        self.rows = rows
        self.accessWarnings = accessWarnings
    }
}
