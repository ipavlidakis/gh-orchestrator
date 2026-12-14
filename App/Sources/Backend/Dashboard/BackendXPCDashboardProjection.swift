import Foundation
import GitHubCore

/// Projects the current service snapshot into the existing frontend listing and revision contracts.
actor BackendXPCDashboardProjection: DashboardBackend {
    private var issuer = DashboardRevisionReference.Issuer()
    private var generation: BackendXPCGeneration?
    private var listing = DashboardListing(rows: [], accessWarnings: [])
    private var references: [DashboardRevisionReference: BackendXPCReference] = [:]

    func loadDashboard(_ request: DashboardListingRequest) async throws -> DashboardListing { listing }

    func replace(_ snapshot: BackendXPCDashboardSnapshot, generation: BackendXPCGeneration) {
        if generation != self.generation { issuer = DashboardRevisionReference.Issuer() }
        self.generation = generation
        references.removeAll()
        let rows: [DashboardListing.Row] = snapshot.rows.compactMap { row in
            guard let address = row.address.viewerAddress else { return nil }
            let revision = issuer.issue(address: address, headOID: row.reference?.head)
            references[revision] = row.reference
            return DashboardListing.Row(row: row, revision: revision)
        }
        let warnings: [DashboardAccessWarning]
        if case .partial(_, let reported) = snapshot {
            warnings = reported.map { warning in
                let scope: DashboardAccessWarning.Scope
                if let field = warning.field {
                    scope = .field(
                        page: warning.page, index: warning.index, address: warning.address?.viewerAddress,
                        field: field == .head ? .headOID : .checkVerdict
                    )
                } else {
                    scope = .searchRow(page: warning.page, index: warning.index)
                }
                return DashboardAccessWarning(scope: scope, message: warning.message ?? "Some pull request data was unavailable.")
            }
        } else {
            warnings = []
        }
        listing = DashboardListing(rows: rows, accessWarnings: warnings)
    }

    func resolve(_ revision: DashboardRevisionReference) throws -> BackendXPCReference {
        guard issuer.owns(revision) else { throw BackendXPCFailure.expiredReference }
        guard revision.headOID != nil else { throw DashboardDetailError.missingHead }
        guard let reference = references[revision] else { throw BackendXPCFailure.staleReference }
        return reference
    }
}

private extension DashboardListing.Row {
    init(row: BackendXPCDashboardRow, revision: DashboardRevisionReference) {
        let review: ReviewStatus = switch row.review {
        case .none: .none
        case .required: .reviewRequired
        case .approved: .approved
        case .changesRequested: .changesRequested
        }
        let mergeable: MergeableState = switch row.mergeability {
        case .unknown: .unknown
        case .conflicting: .conflicting
        case .mergeable: .mergeable
        }
        let checks: CheckRollupState = switch row.checks {
        case .missing: .none
        case .withheld: .unavailable
        case .pending: .pending
        case .successful: .passing
        case .failed: .failing
        }
        self.init(
            revision: revision, title: row.title, url: row.url, authorLogin: row.author, isDraft: row.isDraft,
            createdAt: row.createdAt, updatedAt: row.updatedAt ?? .distantPast,
            reviewStatus: review, mergeable: mergeable, checkRollupState: checks
        )
    }
}
