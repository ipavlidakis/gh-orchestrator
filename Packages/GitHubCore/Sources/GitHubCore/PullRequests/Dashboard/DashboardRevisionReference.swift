import Foundation

/// References a listed PR head in the backend and credential session that produced it.
///
/// Keep the reference with the row and pass it back for lazy reads or commands. The
/// issuing backend checks the session before resolving it. An absent head cannot be
/// used for a head-scoped operation.
public struct DashboardRevisionReference: Hashable, Sendable {
    public let address: PullRequestAddress
    public let headOID: String?

    let serviceID: UUID
    let generation: UInt64

    init(_ revision: DashboardPullRequestRevision, serviceID: UUID) {
        address = revision.address
        headOID = revision.headOID
        self.serviceID = serviceID
        generation = revision.generation
    }
}
