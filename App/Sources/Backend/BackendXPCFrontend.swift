import Foundation
import GitHubCoreModels

/// Composes the app's typed XPC adapters without creating a local authenticated request client.
struct BackendXPCFrontend: Sendable {
    let connection: XPCBackendConnection
    let settingsChanges = BackendXPCSettingsChanges()

    func settingsService() -> BackendXPCSettingsAdapter {
        BackendXPCSettingsAdapter { [connection] request in
            guard case .settings(let result) = try await connection.read(.settings(request)) else {
                throw BackendXPCFailure.invalidMessage
            }
            return result
        }
    }

    func viewerService(address: PullRequestAddress) -> BackendXPCViewerAdapter {
        let scope = XPCBackendRequestScope(connection: connection, address: BackendXPCAddress(viewerAddress: address))
        let provider: BackendXPCActionsProvider<PullRequestActionsRevision> = actions(using: scope) { revision in
            guard case .xpc(let reference) = revision else { throw BackendXPCFailure.expiredReference }
            return .viewer(reference)
        }
        return BackendXPCViewerAdapter(address: address, requests: scope, actions: provider)
    }

    @MainActor
    func dashboardDriver(onSessionRejected: @escaping @MainActor () -> Void) -> BackendXPCDashboardDriver {
        let projection = BackendXPCDashboardProjection()
        let actions: BackendXPCActionsProvider<DashboardRevisionReference> = actions(using: connection) { revision in
            .dashboard(try await projection.resolve(revision))
        }
        let details = BackendXPCDashboardDetails(
            read: { [connection] request in
                guard case .dashboard(let result) = try await connection.read(.dashboard(request)) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return result
            },
            write: { [connection] request in
                guard case .dashboard(let result) = try await connection.write(.dashboard(request), id: request.commandID) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return result
            },
            resolve: { try await projection.resolve($0) },
            actions: actions
        )
        return BackendXPCDashboardDriver(
            connection: connection, projection: projection,
            dataSource: LiveDashboardDataSource(listing: projection, details: details),
            settingsChanges: settingsChanges, onSessionRejected: onSessionRejected
        )
    }

    private func actions<Revision: Sendable>(
        using requests: any XPCBackendRequesting,
        origin: @escaping @Sendable (Revision) async throws -> BackendXPCActionsOrigin
    ) -> BackendXPCActionsProvider<Revision> {
        BackendXPCActionsProvider(
            read: { request in
                guard case .actionsFeature(let result) = try await requests.read(.actionsFeature(request)) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return result
            },
            write: { request in
                guard case .actionsFeature(let result) = try await requests.write(.actionsFeature(request), id: request.commandID) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return result
            },
            origin: origin
        )
    }
}
