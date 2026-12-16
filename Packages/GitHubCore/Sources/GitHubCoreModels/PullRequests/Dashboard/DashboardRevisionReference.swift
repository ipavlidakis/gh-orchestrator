import Foundation

/// References a listed PR head in the backend and credential session that produced it.
///
/// Keep the reference with the row and pass it back for lazy reads or commands. The
/// issuing backend checks the session before resolving it. An absent head cannot be
/// used for a head-scoped operation.
public struct DashboardRevisionReference: Hashable, Sendable {
    /// Issues references for one independent backend authorization scope.
    ///
    /// Keep the issuer with the active scope. Replace it when that scope changes and
    /// use ``owns(_:)`` before resolving a reference.
    public struct Issuer: Sendable {
        private let id = UUID()

        /// Creates a distinct issuer for an independent backend.
        public init() {}

        /// Issues a reference for a PR and its listed head.
        ///
        /// The head is normalized to lowercase. A missing or invalid commit ID produces
        /// a reference with no usable head.
        public func issue(address: PullRequestAddress, headOID: String?) -> DashboardRevisionReference {
            DashboardRevisionReference(
                address: address, headOID: DashboardPullRequestRevision.normalizedHeadOID(headOID), origin: .independent(id)
            )
        }

        /// Reports whether this issuer created the reference. The backend still checks the current head.
        public func owns(_ reference: DashboardRevisionReference) -> Bool {
            reference.origin == .independent(id)
        }
    }

    public let address: PullRequestAddress
    public let headOID: String?

    private let origin: Origin

    private enum Origin: Hashable, Sendable {
        case independent(UUID)
        case gitHubClient(serviceID: UUID, generation: UInt64)
    }

    private init(address: PullRequestAddress, headOID: String?, origin: Origin) {
        self.address = address
        self.headOID = headOID
        self.origin = origin
    }

    package init(_ revision: DashboardPullRequestRevision, serviceID: UUID) {
        self.init(
            address: revision.address, headOID: revision.headOID,
            origin: .gitHubClient(serviceID: serviceID, generation: revision.generation)
        )
    }

    package func gitHubGeneration(for serviceID: UUID) -> UInt64? {
        guard case .gitHubClient(let issuer, let generation) = origin, issuer == serviceID else { return nil }
        return generation
    }
}
