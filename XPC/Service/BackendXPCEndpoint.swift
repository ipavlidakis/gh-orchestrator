import Foundation

final class BackendXPCEndpoint: NSObject, BackendXPCServiceWire, Sendable {
    private let state: BackendXPCState
    private let session = XPCServiceSession()
    private let ordinary: BackendXPCServiceConnection

    init(state: BackendXPCState, versions: BackendXPCVersionRange = .current) {
        self.state = state
        let session = self.session
        ordinary = BackendXPCServiceConnection(
            state: state, versions: versions, session: session
        )
    }

    func install(on connection: NSXPCConnection, requirement: String) {
        connection.setCodeSigningRequirement(requirement)
        connection.exportedInterface = NSXPCInterface(with: BackendXPCServiceWire.self)
        connection.exportedObject = self
        connection.interruptionHandler = { [weak connection, session, ordinary] in
            session.invalidate()
            connection?.invalidate()
            Task { await ordinary.close() }
        }
        connection.invalidationHandler = { [session, ordinary] in
            session.invalidate()
            Task { await ordinary.close() }
        }
        connection.resume()
    }

    func backendHello(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await ordinary.hello(bytes)) }
    }

    func backendExchange(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await ordinary.exchange(bytes)) }
    }

    func prepareSession(reply: @escaping (String?, Data?) -> Void) {
        let offer = session.prepare()
        reply(offer?.id.uuidString, offer?.publicKey)
    }

    func installSession(
        _ offer: String, accountGeneration: String, encapsulatedKey: Data, ciphertext: Data,
        reply: @escaping (Bool) -> Void
    ) {
        guard let id = UUID(uuidString: offer), let generation = UUID(uuidString: accountGeneration) else {
            reply(false)
            return
        }
        let installation = XPCSessionMaterial.Installation(
            offer: id, generation: generation, encapsulatedKey: encapsulatedKey, ciphertext: ciphertext
        )
        // The reply block belongs to the NSXPC export and may be called asynchronously.
        let reply = InstallationReply(send: reply)
        Task {
            let dashboard = await ordinary.usesRustDashboardFixture
            let settings = await ordinary.usesRustSettingsFixture
            let viewerFiles = await ordinary.usesRustViewerFilesFixture
            let dashboardActions = await ordinary.usesRustDashboardActionsFixture
            let scheduler = await ordinary.usesRustSchedulerFixture
            let dashboardDetails = await ordinary.usesRustDashboardDetailsFixture
            let viewerActions = await ordinary.usesRustViewerActionsFixture
            let viewerConversation = await ordinary.usesRustViewerConversationFixture
            let viewerFreshReads = await ordinary.usesRustViewerFreshReadsFixture
            let viewerWrites = await ordinary.usesRustViewerWritesFixture
            let actionsWrites = await ordinary.usesRustActionsWritesFixture
            let actionsLogs = await ordinary.usesRustActionsLogPreviewFixture
            reply.send(await state.install(
                installation, on: session, connection: ordinary.id, dashboard: dashboard, settings: settings,
                viewerFiles: viewerFiles, dashboardActions: dashboardActions, viewerActions: viewerActions,
                actionsLogs: actionsLogs, viewerConversation: viewerConversation, dashboardDetails: dashboardDetails,
                viewerFreshReads: viewerFreshReads, scheduler: scheduler, actionsWrites: actionsWrites, viewerWrites: viewerWrites
            ))
        }
    }

    private struct InstallationReply: @unchecked Sendable {
        let send: (Bool) -> Void
    }
}
