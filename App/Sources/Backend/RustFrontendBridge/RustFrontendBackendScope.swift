import Foundation
import GitHubCoreModels

/// Owns one consumer's feed, optional direct viewer binding, and issued references.
@MainActor
final class RustFrontendBackendScope {
    let kind: BackendXPCScope
    private let connection: XPCBackendConnection
    private let viewer: XPCBackendRequestScope?
    private var feed: BackendXPCSubscriptionClient?
    private var account: UUID?
    private var dashboardRows: [UUID: BackendXPCDashboardRow] = [:]
    private var dashboardHandles: [UUID: UUID] = [:]
    private var viewerReference: BackendXPCReference?
    private var selections: [UUID: BackendXPCActionsSelection] = [:]
    private var closed = false
    private(set) var revision = UUID()

    init(kind: BackendXPCScope, connection: XPCBackendConnection) {
        self.kind = kind
        self.connection = connection
        if case .pullRequest(let address) = kind {
            viewer = XPCBackendRequestScope(connection: connection, address: address)
        } else {
            viewer = nil
        }
    }

    func checkAccount(_ account: UUID) throws {
        guard !closed else { throw BackendXPCFailure.expiredReference }
        guard self.account == nil || self.account == account else { throw BackendXPCFailure.staleGeneration }
        self.account = account
    }

    func synchronize(
        wait: Bool, in context: XPCBackendConnection.Context
    ) async throws -> (BackendXPCSubscriptionClient.State, [RustFrontendDashboardReference]) {
        let bound = try await bind(context)
        let subscription: BackendXPCSubscriptionClient
        if let feed {
            subscription = feed
        } else {
            let client = await connection.makeSubscription(for: kind)
            try Task.checkCancellation()
            guard !closed else { throw BackendXPCFailure.expiredReference }
            subscription = feed ?? client
            feed = subscription
        }
        let state = try await subscription.synchronizeState(wait: wait, on: bound.peer)
        try await connection.checkCurrent(bound)
        guard !closed, state.checkpoint.generation.account == account else { throw BackendXPCFailure.staleGeneration }
        if case .dashboard(let snapshot) = state.snapshot {
            if state.changed {
                var rows: [UUID: BackendXPCDashboardRow] = [:]
                for row in snapshot.rows {
                    if let reference = row.reference { rows[reference.id] = row }
                }
                if rows.mapValues(\.reference) != dashboardRows.mapValues(\.reference) {
                    let previous = dashboardRows
                    let handles = dashboardHandles
                    clearReferences()
                    for (id, row) in rows {
                        if previous[id]?.reference == row.reference, let retained = handles[id] {
                            dashboardHandles[id] = retained
                        } else {
                            dashboardHandles[id] = UUID()
                        }
                    }
                }
                dashboardRows = rows
            }
            let references = snapshot.rows.compactMap { row -> RustFrontendDashboardReference? in
                guard let id = row.reference?.id, let handle = dashboardHandles[id] else { return nil }
                return RustFrontendDashboardReference(address: row.address, handle: handle)
            }
            return (state, references)
        }
        if case .pullRequest = kind, state.changed { clearReferences() }
        return (state, [])
    }

    func dashboardChecks(reference: UUID, limit: Int) throws -> BackendXPCDashboardRead {
        guard let id = dashboardHandles.first(where: { $0.value == reference })?.key,
              let row = dashboardRows[id], let issued = row.reference else { throw BackendXPCFailure.expiredReference }
        let limits = PullRequestSnapshotQueryLimits(
            searchResultLimit: 1, reviewThreadLimit: 1, reviewThreadCommentLimit: 1, checkContextLimit: limit
        )
        return .checks(issued, verdict: row.checks.rollup, limits: .init(limits))
    }

    func read(_ operation: BackendXPCRead, in context: XPCBackendConnection.Context) async throws -> BackendXPCReadResult {
        let captured = revision
        switch operation {
        case .viewer(let request):
            guard kind == .pullRequest(request.address) else { throw BackendXPCFailure.expiredReference }
        case .dashboard(let request):
            try validate(request.reference, as: kind)
        case .settings, .repositories:
            guard kind == .repositories else { throw BackendXPCFailure.invalidMessage }
        case .actionsFeature(.details(let origin, _)):
            switch origin {
            case .dashboard(let reference): try validate(reference, as: kind)
            case .viewer(let reference): try validate(reference, as: .pullRequest(reference.address))
            }
        case .actionsFeature(.jobLog(let selection)), .actionsFeature(.confirmRetry(let selection, _)):
            try validate(selection)
        default:
            throw BackendXPCFailure.invalidMessage
        }
        let bound = try await bind(context)
        try checkRevision(captured)
        let result = try await connection.read(operation, in: bound)
        try await connection.checkCurrent(bound)
        try checkRevision(captured)
        switch result {
        case .viewer(.checks(let page)):
            if viewerReference != page.actionsReference { selections.removeAll() }
            viewerReference = page.actionsReference
        case .actionsFeature(.details(let selection, _)):
            if selections.count >= 64 { selections.removeAll() }
            selections[selection.id] = selection
        default: break
        }
        return result
    }

    func prepare(
        _ operation: BackendXPCWrite, command: UUID, in context: XPCBackendConnection.Context
    ) async throws -> (XPCBackendConnection.Context, UUID) {
        let captured = revision
        switch operation {
        case .viewer(let request):
            guard kind == .pullRequest(request.address) else { throw BackendXPCFailure.expiredReference }
        case .dashboard(let request):
            guard request.commandID == command else { throw BackendXPCFailure.invalidMessage }
            try validate(request.reference, as: kind)
        case .actionsFeature(.rerunFailedJobs(let selection, let id)):
            guard id == command else { throw BackendXPCFailure.invalidMessage }
            try validate(selection)
        default: throw BackendXPCFailure.invalidMessage
        }
        let bound = try await bind(context)
        try checkRevision(captured)
        return (bound, captured)
    }

    func clearReferences() {
        revision = UUID()
        dashboardRows.removeAll()
        dashboardHandles.removeAll()
        viewerReference = nil
        selections.removeAll()
    }

    func close() async {
        closed = true
        clearReferences()
        await feed?.close()
        await viewer?.close()
    }

    private func bind(_ context: XPCBackendConnection.Context) async throws -> XPCBackendConnection.Context {
        try checkAccount(context.generation.account)
        if let viewer { return try await viewer.bind(to: context) }
        return context
    }

    private func validate(_ reference: BackendXPCReference, as expected: BackendXPCScope) throws {
        guard expected == kind, reference.scope == kind else { throw BackendXPCFailure.expiredReference }
        switch kind {
        case .dashboard:
            guard dashboardRows[reference.id]?.reference == reference else { throw BackendXPCFailure.expiredReference }
        case .pullRequest:
            guard viewerReference == reference else { throw BackendXPCFailure.expiredReference }
        default: throw BackendXPCFailure.expiredReference
        }
    }

    private func validate(_ selection: BackendXPCActionsSelection) throws {
        guard selections[selection.id] == selection else { throw BackendXPCFailure.expiredReference }
    }

    private func checkRevision(_ captured: UUID) throws {
        guard !closed else { throw BackendXPCFailure.expiredReference }
        guard revision == captured else { throw BackendXPCFailure.staleReference }
    }
}
