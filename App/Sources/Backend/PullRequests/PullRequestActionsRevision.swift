import GitHubCoreModels

/// The check revision displayed in the viewer, backed by the selected backend's authority.
enum PullRequestActionsRevision: Hashable, Sendable {
    case inProcess(DashboardPullRequestRevision)
    case xpc(BackendXPCReference)

    var headOID: String? {
        switch self {
        case .inProcess(let revision): revision.headOID
        case .xpc(let reference): reference.head
        }
    }

    func hash(into hasher: inout Hasher) {
        switch self {
        case .inProcess(let revision):
            hasher.combine(0)
            hasher.combine(revision)
        case .xpc(let reference):
            hasher.combine(1)
            hasher.combine(reference.id)
        }
    }
}
