import Foundation
#if RUST_BACKEND_BRIDGE
import GitHubCoreModels
#endif

/// Owns the service checkpoints, subscriptions and request fences independently of connection lifetime.
actor BackendXPCState {
    enum Schedule: Hashable, Sendable {
        case dashboard, notifications
    }

    private struct ScopeState {
        var revision: UInt64 = 0
        var snapshot: BackendXPCSnapshot
        var events: [BackendXPCEvent] = []
    }

    private struct Subscriber {
        let connection: UUID
        let scope: BackendXPCScope
    }

    private struct Waiter {
        let key: RequestKey
        let after: BackendXPCCursor?
        let continuation: CheckedContinuation<BackendXPCResult, Never>
    }

    private struct RequestKey: Hashable {
        let connection: UUID
        let request: UUID
    }

    private struct DashboardRefresh {
        let owner: RequestKey
        let generation: BackendXPCGeneration
        var loadingRevision: UInt64?
    }

    private struct InterruptedDashboard {
        let owner: RequestKey
        let category: BackendXPCDashboardCategory
        let generation: BackendXPCGeneration
        let loadingRevision: UInt64
        var configuredConnection: UUID?
    }

    private struct InstalledConnection {
        let id: UUID
        let credential: BackendXPCSessionContext
    }

    private struct ConfigurationPreparation {
        let id = UUID()
        let task: Task<Void, Never>
    }

    nonisolated let incarnation: UUID
    private(set) var generation: BackendXPCGeneration
    private var notificationGeneration: BackendXPCGeneration
    private var signedIn = false
#if !RUST_ONLY_BACKEND
    private let runtime: any BackendXPCFeatureRuntime
#endif
#if RUST_BACKEND_BRIDGE
#if !RUST_ONLY_BACKEND
    private enum FixtureMode {
        case swift, user, dashboard, settings, viewerFiles, dashboardActions, viewerActions, viewerConversation, scheduler, integrated, production

        var isIntegrated: Bool { self == .integrated || self == .production }
        var ownsSchedules: Bool { self == .scheduler || isIntegrated }
    }
    private var rustFixture: RustBackendRuntime?
    private var accountCheckPeer: (id: UUID, session: XPCServiceSession)?
    private var fixtureMode: FixtureMode?
    private var usesRustFixture: Bool {
        fixtureMode == .user || fixtureMode == .dashboard || fixtureMode == .settings || fixtureMode == .viewerFiles
            || fixtureMode == .dashboardActions || fixtureMode == .viewerActions || fixtureMode == .viewerConversation
            || fixtureMode?.ownsSchedules == true
    }
    private var swiftFixtureEntries: UInt64 = 0
    private var swiftScheduleTimers: UInt64 = 0
#else
    private var rustFixture: RustBackendRuntime?
    private var accountCheckPeer: (id: UUID, session: XPCServiceSession)?
#endif
    private struct RustDashboardWork: Equatable {
        let key: RequestKey
        let generation: BackendXPCGeneration
        let listing: BackendXPCRustDashboardListing
    }
    private var rustDashboardWork: RustDashboardWork?
    private struct RustViewerBinding: Equatable {
        let id: UUID
        let connection: UUID
        let address: BackendXPCAddress
        let generation: BackendXPCGeneration
        let subscription: UUID?
        let reference: BackendXPCReference?
    }
    private var rustViewerBindings: [BackendXPCAddress: RustViewerBinding] = [:]
    private var rustDashboardProjection: BackendXPCEvent?
#endif
    private let historyLimit: Int
    private var scopes: [BackendXPCScope: ScopeState] = [:]
    private var connections: [UUID: UInt64] = [:]
    private var connectionSequence: UInt64 = 0
    private var lastInstallation: UInt64 = 0
    private var installedConnection: InstalledConnection?
    private let requiresSessionInstallation: Bool
    private var subscriptions: [UUID: Subscriber] = [:]
    private var requests: [RequestKey: Task<BackendXPCResult, Never>] = [:]
    private var waiters: [UUID: Waiter] = [:]
    private var pendingCancellation: [UUID: [UUID]] = [:]
    private var refreshing: [BackendXPCDashboardCategory: DashboardRefresh] = [:]
    private var refreshAfterCurrent: Set<BackendXPCDashboardCategory> = []
    private var interruptedDashboard: InterruptedDashboard?
    private var configured: BackendXPCConfigurationChange?
    private var configurationPreparation: ConfigurationPreparation?
    private var dashboardTimer: Task<Void, Never>?
    private var notificationTimer: Task<Void, Never>?
    private var rejectedAccount: UUID?
    private var rejectedConnection: UUID?
    private var notificationRefresh: Task<Void, Never>?
#if !RUST_ONLY_BACKEND
    private let sleep: @Sendable (Schedule, Duration) async throws -> Void
#endif
#if RUST_BACKEND_FIXTURE_APP
    var schedulerReferenceIdle: Bool { refreshing.isEmpty && notificationRefresh == nil }
    var schedulerReferenceNotificationWaiting: Bool {
        waiters.keys.contains { subscriptions[$0]?.scope == .notifications }
    }
#endif

#if DEBUG
    private var dashboardReadGate: (@Sendable () async -> Void)?

    func setDashboardReadGate(_ gate: (@Sendable () async -> Void)?) {
        dashboardReadGate = gate
    }
#endif
    // Receipts persist across connection loss. Saturation fails closed until the generation advances.
    private var writes: Set<UUID> = []
    private let writeLimit = 16_384

#if !RUST_ONLY_BACKEND
    init(
        runtime: any BackendXPCFeatureRuntime, historyLimit: Int = 64, requiresSessionInstallation: Bool = false,
        incarnation: UUID = UUID(),
        sleep: @escaping @Sendable (Schedule, Duration) async throws -> Void = { _, duration in
            try await Task.sleep(for: duration)
        }
    ) {
        self.runtime = runtime
        self.historyLimit = min(max(1, historyLimit), 64)
        self.requiresSessionInstallation = requiresSessionInstallation
        self.incarnation = incarnation
        self.sleep = sleep
        let initialGeneration = BackendXPCGeneration()
        generation = initialGeneration
        notificationGeneration = initialGeneration
    }

#endif
#if RUST_ONLY_BACKEND
    init(incarnation: UUID = UUID()) {
        self.incarnation = incarnation
        historyLimit = 64
        requiresSessionInstallation = true
        let initialGeneration = BackendXPCGeneration()
        generation = initialGeneration
        notificationGeneration = initialGeneration
    }
#endif

    deinit {
        configurationPreparation?.task.cancel()
        dashboardTimer?.cancel()
        notificationTimer?.cancel()
        notificationRefresh?.cancel()
    }

    func attach(_ connection: UUID) throws {
        guard connections.count < 16, connectionSequence < .max else { throw BackendXPCFailure.capacityExceeded }
        connectionSequence += 1
        connections[connection] = connectionSequence
    }

    func install(
        _ installation: XPCSessionMaterial.Installation, on session: XPCServiceSession, connection: UUID,
        capabilities: Set<BackendXPCCapability> = []
    ) async -> Bool {
#if RUST_ONLY_BACKEND
#if RUST_BACKEND_BRIDGE
        guard capabilities == BackendXPCCapability.ordinary.union([.rustGitHub]),
              let rustFixture else { return false }
#else
        return false
#endif
#endif
#if !RUST_ONLY_BACKEND || RUST_BACKEND_BRIDGE
        let account = installation.generation
        let credential = BackendXPCSessionContext(session: session, account: account)
        guard requiresSessionInstallation, account != rejectedAccount,
              let sequence = connections[connection], sequence > lastInstallation,
              session.install(installation, onExpiry: { [weak self, weak session] in
                  guard let session else { return }
                  await self?.reject(BackendXPCSessionContext(session: session, account: account))
              }) else { return false }
#if RUST_BACKEND_BRIDGE
#if RUST_ONLY_BACKEND
        let accepted = (try? session.withCurrentSession(generation: account) { material in
            material.transport == .rustGitHub && rustFixture.installGitHub(
                connection: connection, account: account, session: session
            )
        }) == true
#else
        let selected = rustFixtureMode(capabilities)
        let integrated = selected.isIntegrated
        let accepted = try? session.withCurrentSession(generation: account) { material in
            let mode: FixtureMode = material.transport == .swift ? .swift : selected
            guard (selected == .user || mode == selected), (mode == .production) == (material.transport == .rustGitHub),
                  fixtureMode == nil || fixtureMode == mode
                    || (canReplaceRuntime(with: mode) && generation.account != account) else { return false }
            if mode == .production {
                guard rustFixture?.install(
                    connection: connection, account: account, session: session, route: .gitHub,
                    dashboard: false, settings: false, viewerFiles: true, dashboardActions: false, viewerActions: false,
                    actionsLogs: true, viewerConversation: false, dashboardDetails: true, viewerFreshReads: true,
                    scheduler: false, actionsWrites: true, viewerWrites: true, integrated: true
                ) == true else { return false }
            } else if let endpoint = material.rustFixtureEndpoint {
                guard rustFixture?.install(
                    connection: connection, account: account, session: session, endpoint: endpoint,
                    dashboard: selected == .dashboard || selected == .viewerFiles, settings: selected == .settings,
                    viewerFiles: integrated || selected == .viewerFiles, dashboardActions: selected == .dashboardActions,
                    viewerActions: selected == .viewerActions, actionsLogs: integrated || capabilities.contains(.rustActionsLogPreviewFixture),
                    viewerConversation: selected == .viewerConversation,
                    dashboardDetails: integrated || capabilities.contains(.rustDashboardDetailsFixture),
                    viewerFreshReads: integrated || capabilities.contains(.rustViewerFreshReadsFixture), scheduler: selected == .scheduler,
                    actionsWrites: integrated || capabilities.contains(.rustActionsWritesFixture),
                    viewerWrites: integrated || capabilities.contains(.rustViewerWritesFixture), integrated: integrated
                ) == true
                else { return false }
            }
            if fixtureMode == .production, mode == .swift {
                rustFixture?.retire(account: generation.account)
                rustFixture = nil
            }
            fixtureMode = mode
            return true
        }
#endif
        guard accepted == true else {
            session.invalidate()
            return false
        }
        accountCheckPeer?.session.invalidate()
        accountCheckPeer = nil
#endif
        if let previous = installedConnection { detach(previous.id) }
        lastInstallation = sequence
        installedConnection = InstalledConnection(id: connection, credential: credential)
        rejectedAccount = nil
#if !RUST_ONLY_BACKEND
        let previous = generation.account
#endif
        replaceAccountGeneration(account: account, signedIn: true)
#if !RUST_ONLY_BACKEND
#if RUST_BACKEND_BRIDGE
        if usesRustFixture { return (try? checkConnection(connection)) != nil }
#endif
        if previous != account { await runtime.retireAccount(previous) }
#endif
        return (try? checkConnection(connection)) != nil
#endif
    }

    func detach(_ connection: UUID) {
        connections.removeValue(forKey: connection)
#if RUST_BACKEND_BRIDGE
        for binding in rustViewerBindings.values.filter({ $0.connection == connection }) { clearRustViewer(binding) }
        if accountCheckPeer?.id == connection {
            accountCheckPeer?.session.invalidate()
            accountCheckPeer = nil
        }
#endif
        if installedConnection?.id == connection {
#if !RUST_ONLY_BACKEND
            recordInterruptedDashboard(on: connection)
#endif
            installedConnection?.credential.session.invalidate()
#if RUST_BACKEND_BRIDGE
            rustFixture?.detach(connection: connection)
            if rustDashboardWork?.key.connection == connection { rustDashboardWork = nil }
#endif
            installedConnection = nil
            notificationRefresh?.cancel()
        }
        pendingCancellation.removeValue(forKey: connection)
        for id in subscriptions.keys.filter({ subscriptions[$0]?.connection == connection }) {
            subscriptions.removeValue(forKey: id)
            finishWaiting(id, failure: detachedFailure(connection))
        }
        for (key, work) in requests where key.connection == connection {
            work.cancel()
        }
    }

#if !RUST_ONLY_BACKEND
    private func recordInterruptedDashboard(on connection: UUID) {
        interruptedDashboard?.configuredConnection = nil
        // Only a configured read or its replacement owns an interrupted checkpoint.
        // Initial baselines and newer terminal snapshots carry no such work.
        guard let category = configuration?.category, let refresh = refreshing[category],
              refresh.owner.connection == connection, refresh.generation == generation,
              requests[refresh.owner]?.isCancelled == false,
              let revision = refresh.loadingRevision, revision == scopeState(.dashboard(category)).revision else { return }
        interruptedDashboard = InterruptedDashboard(
            owner: refresh.owner, category: category, generation: generation, loadingRevision: revision
        )
    }

#endif
    @discardableResult
    func replaceAccountGeneration(account: UUID = UUID(), signedIn: Bool = false) -> BackendXPCGeneration {
        if account == generation.account, signedIn == self.signedIn { return generation }
        self.signedIn = signedIn
        configured = nil
        configurationPreparation?.task.cancel()
        configurationPreparation = nil
        dashboardTimer?.cancel()
        dashboardTimer = nil
        generation = BackendXPCGeneration(account: account, epoch: generation.epoch + 1)
        notificationGeneration = BackendXPCGeneration(
            account: account, configuration: generation.configuration, epoch: max(generation.epoch, notificationGeneration.epoch + 1)
        )
        resetFeatures()
        resetNotifications()
        return generation
    }

#if !RUST_ONLY_BACKEND
    @discardableResult
    func replaceConfigurationGeneration() async -> BackendXPCGeneration {
        let previous = advanceFeatureGeneration()
        let current = generation
        await runtime.retireConfiguration(previous)
        return current
    }

#endif
    private func advanceFeatureGeneration() -> BackendXPCGeneration {
        let previous = generation
#if RUST_BACKEND_BRIDGE
        rustFixture?.retireActionsWrites(previous)
#endif
        let diagnostics = scopeState(.diagnostics).snapshot
        generation.configuration = UUID()
        generation.epoch += 1
        resetFeatures(retaining: diagnostics)
        return previous
    }

    private func resetFeatures(retaining diagnostics: BackendXPCSnapshot? = nil) {
#if RUST_BACKEND_BRIDGE
        rustDashboardProjection = nil
        for binding in Array(rustViewerBindings.values) { clearRustViewer(binding) }
        rustFixture?.cancelActions()
        rustFixture?.cancelDashboardDetail()
#endif
        scopes = scopes.filter { $0.key == .notifications }
        if let diagnostics { scopes[.diagnostics] = ScopeState(snapshot: diagnostics) }
        writes.removeAll()
        refreshing.removeAll()
        refreshAfterCurrent.removeAll()
        interruptedDashboard = nil
        for work in requests.values { work.cancel() }
        for id in waiters.keys.filter({ subscriptions[$0]?.scope != .notifications }) { finishWaiting(id) }
    }

    private func resetNotifications() {
        scopes[.notifications] = nil
        notificationTimer?.cancel()
        notificationTimer = nil
        notificationRefresh?.cancel()
        notificationRefresh = nil
        for id in waiters.keys.filter({ subscriptions[$0]?.scope == .notifications }) { finishWaiting(id) }
    }

    private var configuration: BackendXPCConfiguration? { configured?.configuration }

    func reference(
        scope: BackendXPCScope, address: BackendXPCAddress, head: String, base: String? = nil
    ) throws -> BackendXPCReference {
        guard !head.isEmpty else { throw BackendXPCFailure.missingHead }
        guard case .dashboard = scope else { throw BackendXPCFailure.invalidMessage }
        // Refreshing unchanged rows preserves existing references and open views.
        if case .dashboard(let snapshot) = scopeState(scope).snapshot,
           let current = snapshot.rows.first(where: { $0.address == address })?.reference,
           current.head == head, current.base == base {
            return current
        }
        return BackendXPCReference(
            incarnation: incarnation, generation: generation, scope: scope,
            id: UUID(), address: address, head: head, base: base
        )
    }

    func publish(_ snapshot: BackendXPCSnapshot, scope: BackendXPCScope, generation expected: BackendXPCGeneration) throws {
        guard expected == generation else { throw BackendXPCFailure.staleGeneration }
        let current = scopeState(scope).snapshot
        switch (scope, snapshot) {
        case (.dashboard, .dashboard(let dashboard)):
            for row in dashboard.rows {
                guard let reference = row.reference else { continue }
                guard reference.generation == generation, reference.incarnation == incarnation,
                      reference.scope == scope, reference.address == row.address, !reference.head.isEmpty
                else { throw BackendXPCFailure.staleReference }
            }
        case (.status, .status), (.pullRequest, .invalidation), (.actions, .invalidation), (.repositories, .invalidation): break
        default: throw BackendXPCFailure.invalidMessage
        }
        guard current != snapshot || snapshot == .invalidation else { return }
        try append(.snapshot(snapshot), scope: scope)
    }

    func publish(_ occurrence: BackendXPCNotification, generation expected: BackendXPCGeneration) throws {
        guard expected == notificationGeneration else { throw BackendXPCFailure.staleGeneration }
        guard signedIn else { throw BackendXPCFailure.signedOut }
        try append(.notification(occurrence), scope: .notifications)
    }

    func publish(
        _ diagnostic: BackendXPCDiagnostic, credential: BackendXPCSessionContext, generation expected: BackendXPCGeneration
    ) throws {
        guard expected == generation || expected == notificationGeneration, let installedConnection,
              installedConnection.credential.session === credential.session else { return }
        try checkConnection(installedConnection.id)
        try append(.diagnostic(diagnostic), scope: .diagnostics)
    }

    func reject(_ credential: BackendXPCSessionContext) async {
        guard let installedConnection, installedConnection.credential.session === credential.session,
              generation.account == credential.account else { return }
        rejectedAccount = credential.account
        rejectedConnection = installedConnection.id
#if RUST_BACKEND_BRIDGE
#if RUST_ONLY_BACKEND
        rustFixture?.detach(connection: installedConnection.id, rejected: true)
#else
        if usesRustFixture {
            rustFixture?.detach(connection: installedConnection.id, rejected: true)
            detach(installedConnection.id)
            replaceAccountGeneration(account: credential.account)
            return
        }
#endif
#endif
        detach(installedConnection.id)
        replaceAccountGeneration(account: credential.account)
#if !RUST_ONLY_BACKEND
        await runtime.retireAccount(credential.account)
#endif
    }

    private func scopeState(_ scope: BackendXPCScope) -> ScopeState {
        if let state = scopes[scope] { return state }
        let initial: BackendXPCSnapshot
        switch scope {
        case .dashboard: initial = .dashboard(signedIn ? .loading(lastGood: []) : .signedOut)
        case .notifications: initial = .notifications
        case .diagnostics: initial = .diagnostics([])
        case .status: initial = .status(signedIn ? .idle : .signedOut)
        default: initial = .invalidation
        }
        return ScopeState(snapshot: initial)
    }

    private func cursor(_ scope: BackendXPCScope, _ revision: UInt64) -> BackendXPCCursor {
        let generation = scope == .notifications ? notificationGeneration : self.generation
        return BackendXPCCursor(incarnation: incarnation, generation: generation, scope: scope, revision: revision)
    }

    private func append(_ update: BackendXPCUpdate, scope: BackendXPCScope) throws {
        var state = scopeState(scope)
        // Revision exhaustion or an unexpectedly large snapshot leaves the previous checkpoint intact.
        guard state.revision < .max else { throw BackendXPCFailure.capacityExceeded }
        state.revision += 1
        let event = BackendXPCEvent(cursor: cursor(scope, state.revision), update: update)
        let eventLimit: Int
        if case .dashboard = scope { eventLimit = BackendXPCCodec.maximumMessageBytes / 2 }
        else if scope == .notifications { eventLimit = BackendXPCCodec.maximumMessageBytes / 4 }
        else { eventLimit = 8 * 1024 }
        _ = try BackendXPCCodec.encode(event, limit: eventLimit)
        if case .snapshot(let snapshot) = update { state.snapshot = snapshot }
        if case .diagnostic(let diagnostic) = update, case .diagnostics(let records) = state.snapshot {
            state.snapshot = .diagnostics(Array(([diagnostic] + records).prefix(100)))
        }
        // Snapshot replay can be satisfied by the latest collapsed snapshot. Retain lightweight events only.
        switch scope {
        case .dashboard, .pullRequest, .actions, .repositories:
            state.events.removeAll()
        default:
            state.events.append(event)
            if state.events.count > historyLimit { state.events.removeFirst() }
        }
        scopes[scope] = state
        for id in waiters.keys.filter({ subscriptions[$0]?.scope == scope }) { finishWaiting(id) }
    }

    private func subscribe(_ scope: BackendXPCScope, after: BackendXPCCursor?, key: RequestKey) throws -> BackendXPCSubscription {
        if consumeCancellation(key) { throw BackendXPCFailure.cancelled }
        guard subscriptions.count < 256 else { throw BackendXPCFailure.capacityExceeded }
        let id = key.request
        guard subscriptions[id] == nil else { throw BackendXPCFailure.alreadySubmitted }
#if RUST_BACKEND_BRIDGE
        if usesRustScheduler, let configuration,
           scope == .dashboard(configuration.category) || scope == .notifications {
            let (checkpoint, batch) = try schedulerDelivery(scope, after: after, connection: key.connection)
            subscriptions[id] = Subscriber(connection: key.connection, scope: scope)
            return .init(id: id, checkpoint: checkpoint, delivery: batch)
        }
#endif
        let state = scopeState(scope)
        let checkpoint = cursor(scope, state.revision)
        subscriptions[id] = Subscriber(connection: key.connection, scope: scope)
        return BackendXPCSubscription(id: id, checkpoint: checkpoint, delivery: delivery(scope, after: after))
    }

    private func delivery(_ scope: BackendXPCScope, after: BackendXPCCursor?) -> BackendXPCDelivery {
        let state = scopeState(scope)
        let current = cursor(scope, state.revision)
        if scope == .notifications, let after, after.scope == scope, after.incarnation == incarnation,
           after.generation.account == current.generation.account, after.generation.epoch < current.generation.epoch,
           state.events.first?.cursor.revision == 1 {
            // A continuing subscriber can still read occurrences that arrived during the configuration change.
            return .snapshot(BackendXPCEvent(cursor: cursor(scope, 0), update: .snapshot(state.snapshot)))
        }
        let snapshot = BackendXPCDelivery.snapshot(BackendXPCEvent(cursor: current, update: .snapshot(state.snapshot)))
        guard let after, after.incarnation == incarnation, after.generation == current.generation,
              after.scope == scope, after.revision <= current.revision else { return snapshot }
        guard after.revision != current.revision else { return .events([]) }
        let updates = state.events.filter { $0.cursor.revision > after.revision }
        guard updates.first?.cursor.revision == after.revision + 1 else { return snapshot }
        if scope == .notifications { return .events(Array(updates.prefix(3))) }
        return .events(updates)
    }

    private func validate(_ reference: BackendXPCReference) throws {
        guard reference.incarnation == incarnation, reference.generation == generation else {
            throw BackendXPCFailure.expiredReference
        }
        guard !reference.head.isEmpty else { throw BackendXPCFailure.missingHead }
#if RUST_BACKEND_BRIDGE
        if usesRustScheduler, let installedConnection {
            let (_, batch) = try schedulerDelivery(reference.scope, after: nil, connection: installedConnection.id)
            guard case .snapshot(let event) = batch, case .snapshot(.dashboard(let snapshot)) = event.update,
                  snapshot.rows.contains(where: { $0.reference == reference }) else { throw BackendXPCFailure.staleReference }
            return
        }
#endif
        guard case .dashboard(let snapshot) = scopeState(reference.scope).snapshot,
              snapshot.rows.contains(where: { $0.reference == reference }) else {
            throw BackendXPCFailure.staleReference
        }
    }

#if !RUST_ONLY_BACKEND
    func dispatch(_ request: BackendXPCRequest, connection: UUID) async -> BackendXPCResult {
#if RUST_BACKEND_BRIDGE
        if usesRustFixture {
            swiftFixtureEntries += 1
            return .failed(.unavailable)
        }
#endif
        do {
            if case .retireAccount(let account) = request.operation {
                // Sign-out has already closed the credential-bearing channel. A verified
                // cleanup connection can retire only the exact opaque account it names.
                guard requiresSessionInstallation, let sequence = connections[connection] else { return .failed(.unavailable) }
                if account == generation.account {
                    if let installedConnection { detach(installedConnection.id) }
                    lastInstallation = max(lastInstallation, sequence)
                    replaceAccountGeneration()
                    await runtime.retireAccount(account)
                }
                return .acknowledged
            }
            try checkConnection(connection)
            switch request.operation {
            case .configure(let change, let expected):
                guard expected == generation else { return .failed(.staleGeneration) }
                return try await configure(change, connection: connection)
            case .subscribe(let scope, let after):
                return .subscribed(try subscribe(scope, after: after, key: RequestKey(connection: connection, request: request.id)))
            case .next(let id, let cursor, let wait):
                guard let subscriber = subscriptions[id], subscriber.connection == connection else {
                    return .failed(.expiredReference)
                }
                let batch = delivery(subscriber.scope, after: cursor)
                guard wait, batch == .events([]) else { return .delivery(batch) }
                return await waitForUpdate(id, after: cursor, key: RequestKey(connection: connection, request: request.id))
            case .unsubscribe(let id):
                if subscriptions[id]?.connection == connection {
                    subscriptions.removeValue(forKey: id)
                    finishWaiting(id, failure: .cancelled)
                }
                return .acknowledged
            case .cancel(let id):
                let key = RequestKey(connection: connection, request: id)
                if let work = requests[key] {
                    work.cancel()
                } else if subscriptions[id]?.connection == connection {
                    subscriptions.removeValue(forKey: id)
                    finishWaiting(id, failure: .cancelled)
                } else if let subscription = waiters.first(where: { $0.value.key == key })?.key {
                    finishWaiting(subscription, failure: .cancelled)
                } else {
                    // A cancel selector can reach this actor ahead of the task for its request.
                    recordPendingCancellation(id, connection: connection)
                }
                return .acknowledged
            case .refresh(_, let expected, _), .read(_, let expected), .write(_, let expected):
                guard expected == generation else { return .failed(.staleGeneration) }
                guard signedIn else { return .failed(.signedOut) }
                return try await perform(request, connection: connection, generation: expected)
            case .retireAccount, .readTransferChunk, .rustFixtureRead, .rustFixtureAudit, .accountCheck, .rustDashboard,
                 .rustSettingsAudit, .rustViewerFiles, .rustSchedulerClock:
                return .failed(.invalidMessage)
            }
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch {
            return .failed(.unavailable)
        }
    }

#endif
#if RUST_BACKEND_BRIDGE
#if !RUST_ONLY_BACKEND
    func prepareAccountCheckFixture(_ id: UUID, session: XPCServiceSession, production: Bool = false) -> Bool {
        let allowedMode = production ? (fixtureMode == nil || fixtureMode == .production || fixtureMode == .swift)
            : (!usesRustFixture || fixtureMode == .integrated)
        guard requiresSessionInstallation, connections[id] != nil,
              installedConnection == nil, accountCheckPeer == nil, allowedMode else { return false }
        accountCheckPeer = (id, session)
        return true
    }

    private func rustFixtureMode(_ capabilities: Set<BackendXPCCapability>) -> FixtureMode {
        if capabilities.contains(.rustGitHub) { return .production }
        if capabilities.contains(.rustIntegratedFixture) { return .integrated }
        if capabilities.contains(.rustSchedulerFixture) { return .scheduler }
        if capabilities.contains(.rustViewerConversationFixture) { return .viewerConversation }
        if capabilities.contains(.rustViewerActionsFixture) { return .viewerActions }
        if capabilities.contains(.rustDashboardActionsFixture) { return .dashboardActions }
        if capabilities.contains(.rustViewerFilesFixture) { return .viewerFiles }
        if capabilities.contains(.rustSettingsFixture) { return .settings }
        return capabilities.contains(.rustDashboardFixture) ? .dashboard : .user
    }

    func prepareRustFixture(_ capability: BackendXPCCapability) -> Bool {
        let selected = rustFixtureMode([capability])
        if !requiresSessionInstallation, [.dashboardActions, .viewerActions, .viewerConversation, .scheduler, .integrated, .production].contains(selected) {
            return false
        }
        guard fixtureMode == nil || fixtureMode == selected || canReplaceRuntime(with: selected) else { return false }
        if rustFixture == nil {
            rustFixture = RustBackendRuntime(
                incarnation: incarnation,
                onHTTP: { [weak self] attempt, connection, response in
                    Task { await self?.rustFixtureHTTP(attempt, connection: connection, response: response) }
                },
                onWake: { [weak self] id in Task { await self?.rustFixtureWake(id) } }
            )
        }
        return rustFixture?.isAvailable == true
    }

    private func canReplaceRuntime(with mode: FixtureMode) -> Bool {
        guard installedConnection == nil else { return false }
        return (fixtureMode == .swift && mode == .production) || (fixtureMode == .production && mode == .swift)
    }

#endif
#if RUST_ONLY_BACKEND
    func prepareAccountCheck(_ id: UUID, session: XPCServiceSession) -> Bool {
        guard connections[id] != nil, installedConnection == nil, accountCheckPeer == nil else { return false }
        accountCheckPeer = (id, session)
        return true
    }

    func prepareRustRuntime() -> Bool {
        if rustFixture == nil {
            rustFixture = RustBackendRuntime(
                incarnation: incarnation,
                onHTTP: { [weak self] attempt, connection, response in
                    Task { await self?.rustFixtureHTTP(attempt, connection: connection, response: response) }
                },
                onWake: { [weak self] id in Task { await self?.rustFixtureWake(id) } }
            )
        }
        return rustFixture?.isAvailable == true
    }
#endif

    private var hasIntegratedDiagnostics: Bool {
#if RUST_ONLY_BACKEND
        true
#else
        fixtureMode?.isIntegrated == true
#endif
    }

    private var usesRustScheduler: Bool {
#if RUST_ONLY_BACKEND
        true
#else
        fixtureMode?.ownsSchedules == true
#endif
    }

    private func rustFixtureHTTP(_ attempt: UInt64, connection: UUID, response: RustBackendHTTP.Response) async {
        let diagnostic = rustFixture?.completed(attempt: attempt, connection: connection, response: response)
        if let diagnostic, hasIntegratedDiagnostics, let installedConnection, installedConnection.id == connection {
            if diagnostic.status == 401 {
                await reject(installedConnection.credential)
                return
            }
            try? publish(diagnostic, credential: installedConnection.credential, generation: generation)
        }
        if usesRustScheduler, installedConnection?.id == connection { finishSchedulerWaiters(connection) }
    }

    private func rustFixtureWake(_ id: UUID) {
        rustFixture?.wake(id)
        if hasIntegratedDiagnostics, let installedConnection { finishSchedulerWaiters(installedConnection.id) }
    }

#if RUST_ONLY_BACKEND
    func dispatchRustRuntime(
        _ request: BackendXPCRequest, connection: UUID
    ) async -> BackendXPCResult {
        guard let sequence = connections[connection] else { return .failed(detachedFailure(connection)) }
        guard let rustFixture else { return .failed(.signedOut) }
        if case .retireAccount(let account) = request.operation {
            if account == generation.account {
                if let installedConnection { detach(installedConnection.id) }
                lastInstallation = max(lastInstallation, sequence)
                rustFixture.retire(account: account)
                replaceAccountGeneration()
            }
            return .acknowledged
        }
        do { try checkConnection(connection) }
        catch { return .failed(.signedOut) }
        switch request.operation {
        case .write(.dashboard(.rerunJob), let expected), .read(.dashboard(.confirmRetry), let expected):
            return await dispatchRustActionsWrite(request, generation: expected, connection: connection)
        case .write(.actionsFeature(.rerunFailedJobs), let expected), .read(.actionsFeature(.confirmRetry), let expected):
            return await dispatchRustActionsWrite(request, generation: expected, connection: connection)
        case .read(.dashboard(let read), let expected):
            return await readRustDashboardDetails(read, expected: expected, request: request.id, connection: connection)
        case .read(.actionsFeature(.jobLog(let selection)), let expected):
            guard let viewer = rustFixture.logSelectionUsesViewer(selection) else { return .failed(.expiredReference) }
            return await readRustActionsLog(
                selection, expected: expected, request: request.id, connection: connection, viewer: viewer
            )
        case .read(.actionsFeature(.details(.dashboard(let reference), let target)), let expected):
            return await readRustActions(reference, target: target, expected: expected, request: request.id, connection: connection, binding: nil)
        case .read(.actionsFeature(.details(.viewer(let reference), let target)), let expected):
            guard reference.scope == .pullRequest(reference.address), let binding = rustViewerBindings[reference.address],
                  binding.connection == connection else { return .failed(.expiredReference) }
            return await readRustActions(reference, target: target, expected: expected, request: request.id,
                                         connection: connection, binding: binding)
        case .rustViewerFiles(let operation):
            return await dispatchRustViewer(operation, request: request.id, connection: connection)
        case .write(.viewer(let operation), let expected):
            return await writeRustViewer(operation, generation: expected, request: request.id, connection: connection)
        case .subscribe(.pullRequest(let address), let after):
            guard let binding = rustViewerBindings[address], binding.connection == connection else { return .failed(.expiredReference) }
            do {
                try checkRustViewer(binding)
                let key = RequestKey(connection: connection, request: request.id)
                return .subscribed(try subscribe(.pullRequest(address), after: after, key: key))
            } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
        case .read(.viewer(let operation), let expected):
            return await readRustViewer(operation, generation: expected, request: request.id, connection: connection)
        case .subscribe(.repositories, let after):
            do {
                return .subscribed(try subscribe(.repositories, after: after, key: RequestKey(connection: connection, request: request.id)))
            } catch {
                return .failed(error as? BackendXPCFailure ?? .unavailable)
            }
        case .unsubscribe(let id) where subscriptions[id]?.scope == .repositories:
            if subscriptions[id]?.connection == connection { subscriptions.removeValue(forKey: id) }
            return .acknowledged
        case .read(.settings, _), .read(.repositories, _):
            guard case .read(let operation, let expected) = request.operation,
                  let installedConnection else { return .failed(.unavailable) }
            guard expected == generation else { return .failed(.staleGeneration) }
            let key = RequestKey(connection: connection, request: request.id)
            guard !consumeCancellation(key) else { return .failed(.cancelled) }
            let result = await withCheckedContinuation { reply in
                rustFixture.submitSettings(operation, generation: expected, request: request.id, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(installedConnection.credential) }
            if case .read = result, expected != generation { return .failed(.staleGeneration) }
            return result
        case .cancel(let request):
            if !rustFixture.cancel(request: request, connection: connection) {
                if subscriptions[request]?.connection == connection {
                    if let binding = rustViewerBindings.values.first(where: { $0.subscription == request }) { clearRustViewer(binding) }
                    subscriptions.removeValue(forKey: request)
                    finishWaiting(request, failure: .cancelled)
                } else if let subscription = waiters.first(where: {
                    $0.value.key == RequestKey(connection: connection, request: request)
                })?.key {
                    finishWaiting(subscription, failure: .cancelled)
                } else {
                    recordPendingCancellation(request, connection: connection)
                }
            }
            return .acknowledged
        case .configure, .refresh, .subscribe, .next, .unsubscribe:
            return await dispatchRustScheduler(request, connection: connection)
        default:
            return .failed(.unavailable)
        }
    }

#else
    func dispatchRustFixture(
        _ request: BackendXPCRequest, connection: UUID, capabilities: Set<BackendXPCCapability>
    ) async -> BackendXPCResult {
        guard let sequence = connections[connection] else { return .failed(detachedFailure(connection)) }
        let selected = rustFixtureMode(capabilities)
        guard fixtureMode == selected, let rustFixture else { return .failed(.signedOut) }
        let integrated = selected.isIntegrated
        let settings = integrated || selected == .settings
        let dashboardActions = integrated || selected == .dashboardActions
        let viewerActions = integrated || selected == .viewerActions
        let viewerConversation = integrated || selected == .viewerConversation
        let scheduler = selected.ownsSchedules
        let viewerFixture = selected == .viewerFiles || viewerActions || viewerConversation
        let usesDashboardLifecycle = selected == .dashboard || dashboardActions || viewerFixture || scheduler
        let actionsWrites = integrated || capabilities.contains(.rustActionsWritesFixture)
        let viewerWrites = integrated || capabilities.contains(.rustViewerWritesFixture)
        if case .retireAccount(let account) = request.operation {
            if account == generation.account {
                if let installedConnection { detach(installedConnection.id) }
                lastInstallation = max(lastInstallation, sequence)
                rustFixture.retire(account: account)
                replaceAccountGeneration()
            }
            return .acknowledged
        }
        do { try checkConnection(connection) }
        catch { return .failed(.signedOut) }
        switch request.operation {
        case .write(.dashboard(.rerunJob), let expected), .read(.dashboard(.confirmRetry), let expected):
            guard actionsWrites, dashboardActions else { return .failed(.unavailable) }
            return await dispatchRustActionsWrite(request, generation: expected, connection: connection)
        case .write(.actionsFeature(.rerunFailedJobs), let expected), .read(.actionsFeature(.confirmRetry), let expected):
            guard actionsWrites, dashboardActions || viewerActions else { return .failed(.unavailable) }
            return await dispatchRustActionsWrite(request, generation: expected, connection: connection)
        case .read(.dashboard(let read), let expected)
            where dashboardActions && (integrated || capabilities.contains(.rustDashboardDetailsFixture)):
            return await readRustDashboardDetails(read, expected: expected, request: request.id, connection: connection)
        case .read(.actionsFeature(.jobLog(let selection)), let expected)
            where integrated || capabilities.contains(.rustActionsLogPreviewFixture) && (dashboardActions || viewerActions):
            let viewer: Bool
            if integrated {
                guard let issued = rustFixture.logSelectionUsesViewer(selection) else { return .failed(.expiredReference) }
                viewer = issued
            } else {
                viewer = viewerActions
            }
            return await readRustActionsLog(
                selection, expected: expected, request: request.id, connection: connection, viewer: viewer
            )
        case .read(.actionsFeature(.details(.dashboard(let reference), let target)), let expected) where dashboardActions:
            return await readRustActions(reference, target: target, expected: expected, request: request.id, connection: connection, binding: nil)
        case .read(.actionsFeature(.details(.viewer(let reference), let target)), let expected) where viewerActions:
            guard reference.scope == .pullRequest(reference.address), let binding = rustViewerBindings[reference.address],
                  binding.connection == connection else { return .failed(.expiredReference) }
            return await readRustActions(reference, target: target, expected: expected, request: request.id,
                                         connection: connection, binding: binding)
        case .rustViewerFiles(let operation) where viewerFixture:
            return await dispatchRustViewer(operation, request: request.id, connection: connection)
        case .write(.viewer(let operation), let expected) where viewerConversation && viewerWrites:
            return await writeRustViewer(operation, generation: expected, request: request.id, connection: connection)
        case .subscribe(.pullRequest(let address), let after) where viewerConversation && viewerWrites:
            guard let binding = rustViewerBindings[address], binding.connection == connection else { return .failed(.expiredReference) }
            do {
                try checkRustViewer(binding)
                let key = RequestKey(connection: connection, request: request.id)
                return .subscribed(try subscribe(.pullRequest(address), after: after, key: key))
            } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
        case .read(.viewer(let operation), let expected) where viewerFixture:
            let viewerFreshReads = integrated || capabilities.contains(.rustViewerFreshReadsFixture)
            switch operation.operation {
            case .fileViewed, .comment:
                guard viewerConversation, viewerFreshReads else { return .failed(.unavailable) }
            case .files where viewerConversation && !viewerFreshReads, .patchPage where viewerConversation && !integrated:
                return .failed(.unavailable)
            default:
                break
            }
            return await readRustViewer(operation, generation: expected, request: request.id, connection: connection)
        case .rustSettingsAudit(let account) where settings:
            guard account == generation.account else { return .failed(.staleGeneration) }
            return rustFixture.audit(swiftEntries: swiftFixtureEntries)
        case .subscribe(.repositories, let after) where settings:
            do {
                return .subscribed(try subscribe(.repositories, after: after, key: RequestKey(connection: connection, request: request.id)))
            } catch {
                return .failed(error as? BackendXPCFailure ?? .unavailable)
            }
        case .unsubscribe(let id) where settings && subscriptions[id]?.scope == .repositories:
            if subscriptions[id]?.connection == connection { subscriptions.removeValue(forKey: id) }
            return .acknowledged
        case .read(.settings, _), .read(.repositories, _):
            guard settings, case .read(let operation, let expected) = request.operation,
                  let installedConnection else { return .failed(.unavailable) }
            guard expected == generation else { return .failed(.staleGeneration) }
            let key = RequestKey(connection: connection, request: request.id)
            guard !consumeCancellation(key) else { return .failed(.cancelled) }
            let result = await withCheckedContinuation { reply in
                rustFixture.submitSettings(operation, generation: expected, request: request.id, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(installedConnection.credential) }
            if case .read = result, expected != generation { return .failed(.staleGeneration) }
            return result
        case .rustFixtureRead(let account):
            guard account == generation.account, let installedConnection else { return .failed(.staleGeneration) }
            let key = RequestKey(connection: connection, request: request.id)
            guard !consumeCancellation(key) else { return .failed(.cancelled) }
            let result = await withCheckedContinuation { reply in
                rustFixture.submit(request: request.id, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(installedConnection.credential) }
            return result
        case .rustFixtureAudit(let account):
            guard account == generation.account else { return .failed(.staleGeneration) }
            return rustFixture.audit(swiftEntries: swiftFixtureEntries)
        case .rustDashboard(let operation):
            guard let installedConnection else { return .failed(.signedOut) }
            if case .audit(let account) = operation {
                guard account == generation.account else { return .failed(.staleGeneration) }
                return rustFixture.audit(swiftEntries: swiftFixtureEntries, dashboard: true)
            }
            if case .list = operation, integrated || configured != nil { return .failed(.unavailable) }
            let key = RequestKey(connection: connection, request: request.id)
            guard !consumeCancellation(key) else { return .failed(.cancelled) }
            let current = generation
            let result = await withCheckedContinuation { reply in
                rustFixture.submitDashboard(operation, generation: current, request: request.id, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(installedConnection.credential) }
            return result
        case .cancel(let request):
            if !rustFixture.cancel(request: request, connection: connection) {
                if usesDashboardLifecycle, subscriptions[request]?.connection == connection {
                    if let binding = rustViewerBindings.values.first(where: { $0.subscription == request }) { clearRustViewer(binding) }
                    subscriptions.removeValue(forKey: request)
                    finishWaiting(request, failure: .cancelled)
                } else if usesDashboardLifecycle, let subscription = waiters.first(where: {
                    $0.value.key == RequestKey(connection: connection, request: request)
                })?.key {
                    finishWaiting(subscription, failure: .cancelled)
                } else {
                    recordPendingCancellation(request, connection: connection)
                }
            }
            return .acknowledged
        case .rustSchedulerClock where scheduler:
            return await dispatchRustScheduler(request, connection: connection)
        case .configure, .refresh, .subscribe, .next, .unsubscribe:
            if scheduler { return await dispatchRustScheduler(request, connection: connection) }
            guard usesDashboardLifecycle else { return .failed(.unavailable) }
            return await dispatchRustDashboardLifecycle(request, connection: connection)
        default:
            return .failed(.unavailable)
        }
    }

#endif

    private func dispatchRustActionsWrite(
        _ request: BackendXPCRequest, generation expected: BackendXPCGeneration, connection: UUID
    ) async -> BackendXPCResult {
        guard let rustFixture, let installedConnection else { return .failed(.signedOut) }
        guard expected == generation else { return .failed(.staleGeneration) }
        let key = RequestKey(connection: connection, request: request.id)
        guard !consumeCancellation(key) else { return .failed(.cancelled) }
        do {
            let command = try RustBackendActionsWriteCodec.encode(request.operation, generation: expected)
            let write: BackendXPCWrite?
            if case .write(let operation, _) = request.operation {
                guard command.command == request.id else { throw BackendXPCFailure.invalidMessage }
                write = operation
            } else {
                write = nil
            }
            let result = await withCheckedContinuation { reply in
                rustFixture.submitActionsWrite(command, generation: expected, request: request.id, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(installedConnection.credential) }
            switch result {
            case .written(let value, _) where write != nil:
                guard let write, write.accepts(value), expected == generation,
                      (try? checkConnection(connection)) != nil else {
                    return .failed(.uncertain(command: command.command))
                }
                try publish(.invalidation, scope: write.invalidation, generation: expected)
            case .read:
                guard expected == generation else { return .failed(.staleGeneration) }
                try checkConnection(connection)
            default:
                break
            }
            return result
        } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
    }

    private func dispatchRustScheduler(_ request: BackendXPCRequest, connection: UUID) async -> BackendXPCResult {
        guard let rustFixture else { return .failed(.unavailable) }
        let key = RequestKey(connection: connection, request: request.id)
        do {
            switch request.operation {
            case .configure(let requested, let expected):
                guard expected == generation else { throw BackendXPCFailure.staleGeneration }
                let change = configured.flatMap { $0.id == requested.id ? $0 : nil } ?? requested
                var dashboard = generation
                var notifications = notificationGeneration
                let previous = configured
                if previous?.id != change.id {
                    if previous?.dashboardScope != change.dashboardScope
                        || previous.map({ change.configuration.changesDashboardListing(from: $0.configuration) }) == true {
                        dashboard.configuration = change.dashboardScope
                        dashboard.epoch += 1
                    }
                    if previous?.notificationScope != change.notificationScope
                        || previous.map({ change.configuration.changesNotifications(from: $0.configuration) }) == true {
                        notifications.configuration = change.notificationScope
                        notifications.epoch += 1
                    }
                }
                let body = try RustBackendSchedulerCodec.configuration(change, dashboard: dashboard, notifications: notifications)
                _ = try rustFixture.schedulerRequest(GH_BRIDGE_SCHEDULER_CONFIGURE, connection: connection, body: body)
                let dashboardChanged = dashboard != generation
                let notificationsChanged = notifications != notificationGeneration
                generation = dashboard
                notificationGeneration = notifications
                configured = change
                if dashboardChanged { resetFeatures(retaining: scopeState(.diagnostics).snapshot) }
                if notificationsChanged { resetNotifications() }
                finishSchedulerWaiters(connection)
                return .configured(cursor(.status, scopeState(.status).revision))
            case .refresh(let category, let expected, let afterMutation):
                guard expected == generation else { throw BackendXPCFailure.staleGeneration }
                guard category == configuration?.category else { throw BackendXPCFailure.unavailable }
                guard !consumeCancellation(key) else { throw BackendXPCFailure.cancelled }
                let result = await withCheckedContinuation { reply in
                    rustFixture.schedulerRefresh(
                        request: request.id, connection: connection, generation: expected, afterMutation: afterMutation, reply: reply
                    )
                    finishSchedulerWaiters(connection)
                }
                guard expected == generation else { throw BackendXPCFailure.staleGeneration }
                return result
            case .subscribe(let scope, let after):
                switch scope {
                case .diagnostics where hasIntegratedDiagnostics:
                    return .subscribed(try subscribe(scope, after: after, key: key))
                case .dashboard, .notifications, .status:
                    return .subscribed(try subscribe(scope, after: after, key: key))
                default: throw BackendXPCFailure.unavailable
                }
            case .next(let id, let after, let wait):
                guard let subscriber = subscriptions[id], subscriber.connection == connection else {
                    throw BackendXPCFailure.expiredReference
                }
                let (_, batch) = try schedulerDelivery(subscriber.scope, after: after, connection: connection)
                guard wait, batch == .events([]) else { return .delivery(batch) }
                return await waitForUpdate(id, after: after, key: key)
            case .unsubscribe(let id):
                if subscriptions[id]?.connection == connection {
                    if let binding = rustViewerBindings.values.first(where: { $0.subscription == id }) { clearRustViewer(binding) }
                    subscriptions.removeValue(forKey: id)
                    finishWaiting(id, failure: .cancelled)
                }
                return .acknowledged
#if !RUST_ONLY_BACKEND
            case .rustSchedulerClock(let account, let milliseconds):
                guard account == generation.account else { throw BackendXPCFailure.staleGeneration }
                if let milliseconds {
                    try rustFixture.schedulerWake(connection: connection, milliseconds: milliseconds)
                    finishSchedulerWaiters(connection)
                }
                guard case .rustFixtureAudit(let audit) = rustFixture.audit(swiftEntries: swiftFixtureEntries) else {
                    throw BackendXPCFailure.unavailable
                }
                return .rustSchedulerAudit(.init(
                    attempts: audit.attempts, swiftEntries: audit.swiftEntries,
                    swiftTimers: swiftScheduleTimers + rustFixture.timersCreated, pendingHTTP: rustFixture.schedulerPendingHTTP,
                    notificationWaiting: waiters.keys.contains { subscriptions[$0]?.scope == .notifications }
                ))
#endif
            default:
                throw BackendXPCFailure.unavailable
            }
        } catch {
            return .failed(error as? BackendXPCFailure ?? .unavailable)
        }
    }

    private func schedulerDelivery(
        _ scope: BackendXPCScope, after: BackendXPCCursor?, connection: UUID
    ) throws -> (BackendXPCCursor, BackendXPCDelivery) {
        guard let rustFixture, let configuration else {
            return (cursor(scope, scopeState(scope).revision), delivery(scope, after: after))
        }
        switch scope {
        case .dashboard(let category) where category == configuration.category:
            let cached = rustDashboardProjection
            let projected = cached?.cursor ?? after
            let bytes = try rustFixture.schedulerRequest(
                GH_BRIDGE_SCHEDULER_DASHBOARD, connection: connection,
                body: RustBackendSchedulerCodec.after(projected, in: scope)
            )
            let (checkpoint, delivery) = try RustBackendSchedulerCodec.dashboard(
                bytes, incarnation: incarnation, generation: generation, category: category,
                milliseconds: rustFixture.schedulerMilliseconds, after: projected
            )
            if case .snapshot(let event) = delivery { rustDashboardProjection = event }
            if after == checkpoint { return (checkpoint, .events([])) }
            if let cached, cached.cursor == checkpoint { return (checkpoint, .snapshot(cached)) }
            return (checkpoint, delivery)
        case .notifications:
            let bytes = try rustFixture.schedulerRequest(
                GH_BRIDGE_SCHEDULER_NOTIFICATIONS, connection: connection, body: RustBackendSchedulerCodec.after(after)
            )
            return try RustBackendSchedulerCodec.notifications(bytes)
        default:
            return (cursor(scope, scopeState(scope).revision), delivery(scope, after: after))
        }
    }

    private func finishSchedulerWaiters(_ connection: UUID) {
        for id in Array(waiters.keys) {
            guard let subscriber = subscriptions[id], subscriber.connection == connection,
                  let waiter = waiters[id] else { continue }
            do {
                let (_, batch) = try schedulerDelivery(subscriber.scope, after: waiter.after, connection: connection)
                if batch != .events([]) {
                    waiters.removeValue(forKey: id)
                    waiter.continuation.resume(returning: .delivery(batch))
                }
            } catch {
                finishWaiting(id, failure: error as? BackendXPCFailure ?? .unavailable)
            }
        }
    }

    private func readRustDashboardDetails(
        _ read: BackendXPCDashboardRead, expected: BackendXPCGeneration, request: UUID, connection: UUID
    ) async -> BackendXPCResult {
        if case .confirmRetry = read { return .failed(.unavailable) }
        guard expected == generation else { return .failed(.staleGeneration) }
        guard let rustFixture, let credential = installedConnection?.credential else { return .failed(.signedOut) }
        guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
        do {
            if configured != nil { try validate(read.reference) }
            let result = await withCheckedContinuation { reply in
                rustFixture.submitDashboardDetail(read, generation: expected, request: request, connection: connection, reply: reply)
            }
            if case .failed(.signedOut) = result { await reject(credential) }
            if case .read = result {
                guard expected == generation else { return .failed(.staleGeneration) }
                try checkConnection(connection)
                if configured != nil { try validate(read.reference) }
            }
            return result
        } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
    }

    private func readRustActionsLog(
        _ selection: BackendXPCActionsSelection, expected: BackendXPCGeneration, request: UUID, connection: UUID, viewer: Bool
    ) async -> BackendXPCResult {
        guard expected == generation else { return .failed(.staleGeneration) }
        guard let rustFixture else { return .failed(.unavailable) }
        guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
        let binding = viewer ? rustViewerBindings[selection.address] : nil
        if viewer {
            guard let binding, binding.connection == connection else { return .failed(.expiredReference) }
            do { try checkRustViewer(binding) }
            catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
        }
        let result = await withCheckedContinuation { reply in
            rustFixture.submitLog(selection, generation: expected, request: request, connection: connection,
                                  binding: binding?.id, reply: reply)
        }
        if case .read = result {
            guard expected == generation else { return .failed(.staleGeneration) }
            if let binding {
                do {
                    guard rustViewerBindings[binding.address] == binding else { throw BackendXPCFailure.expiredReference }
                    try checkRustViewer(binding)
                } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
            }
        }
        return result
    }

    private func readRustActions(
        _ reference: BackendXPCReference, target: ActionsCheckTarget, expected: BackendXPCGeneration,
        request: UUID, connection: UUID, binding: RustViewerBinding?
    ) async -> BackendXPCResult {
        guard expected == generation else { return .failed(.staleGeneration) }
        guard let rustFixture, let credential = installedConnection?.credential else { return .failed(.signedOut) }
        guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
        if let binding {
            do { try checkRustViewer(binding) }
            catch {
                clearRustViewer(binding)
                return .failed(error as? BackendXPCFailure ?? .unavailable)
            }
        }
        let result = await withCheckedContinuation { reply in
            rustFixture.submitActions(reference, target: target, generation: expected, request: request,
                                      connection: connection, binding: binding?.id, reply: reply)
        }
        if case .failed(.signedOut) = result { await reject(credential) }
        if case .read = result {
            guard expected == generation else { return .failed(.staleGeneration) }
            if let binding {
                do {
                    guard rustViewerBindings[binding.address] == binding else { throw BackendXPCFailure.expiredReference }
                    try checkRustViewer(binding)
                } catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
            }
        }
        return result
    }

    private func dispatchRustViewer(
        _ operation: BackendXPCRustViewerFilesOperation, request: UUID, connection: UUID
    ) async -> BackendXPCResult {
        guard let rustFixture else { return .failed(.unavailable) }
        switch operation {
#if RUST_ONLY_BACKEND
        case .audit, .unbind, .bind:
            return .failed(.unavailable)
#else
        case .audit(let account):
            guard account == generation.account else { return .failed(.staleGeneration) }
            return rustFixture.audit(swiftEntries: swiftFixtureEntries)
        case .unbind:
            for binding in rustViewerBindings.values.filter({ $0.connection == connection }) { clearRustViewer(binding) }
            return .acknowledged
        case .bind(let reference, let subscription):
            guard fixtureMode != .production, rustViewerBindings.isEmpty else { return .failed(.alreadySubmitted) }
            guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
            let binding = RustViewerBinding(
                id: UUID(), connection: connection, address: reference.address, generation: reference.generation,
                subscription: subscription, reference: reference
            )
            do { try checkRustViewer(binding) }
            catch { return .failed(error as? BackendXPCFailure ?? .unavailable) }
            rustViewerBindings[binding.address] = binding
            let result = await withCheckedContinuation { reply in
                rustFixture.bindViewer(reference, binding: binding.id, request: request, connection: connection, reply: reply)
            }
            do {
                guard rustViewerBindings[binding.address] == binding else { throw BackendXPCFailure.expiredReference }
                try checkRustViewer(binding)
            } catch {
                clearRustViewer(binding)
                return .failed(error as? BackendXPCFailure ?? .unavailable)
            }
            if case .acknowledged = result { return result }
            clearRustViewer(binding)
            return result
#endif
        case .bindAddress(let address, let viewer, let expected):
#if !RUST_ONLY_BACKEND
            guard fixtureMode == .production else { return .failed(.denied) }
#endif
            guard expected == generation else { return .failed(.staleGeneration) }
            guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
            let binding = RustViewerBinding(
                id: viewer, connection: connection, address: address, generation: expected, subscription: nil, reference: nil
            )
            if rustViewerBindings[address] == binding { return .acknowledged }
            guard !rustViewerBindings.values.contains(where: { $0.id == viewer && $0.address != address }) else {
                return .failed(.invalidMessage)
            }
            if let prior = rustViewerBindings[address] { clearRustViewer(prior) }
            rustViewerBindings[address] = binding
            let result = await withCheckedContinuation { reply in
                rustFixture.bindViewer(address: address, generation: expected, binding: viewer,
                                       request: request, connection: connection, reply: reply)
            }
            do {
                guard rustViewerBindings[address] == binding else { throw BackendXPCFailure.expiredReference }
                try checkRustViewer(binding)
            } catch {
                clearRustViewer(binding)
                return .failed(error as? BackendXPCFailure ?? .unavailable)
            }
            if case .acknowledged = result { return result }
            clearRustViewer(binding)
            return result
        case .closeAddress(let address, let viewer, let expected):
#if !RUST_ONLY_BACKEND
            guard fixtureMode == .production else { return .failed(.denied) }
#endif
            if let binding = rustViewerBindings[address], binding.id == viewer,
               binding.connection == connection, binding.generation == expected { clearRustViewer(binding) }
            return .acknowledged
        }
    }

    private func writeRustViewer(
        _ operation: BackendXPCViewerWrite, generation expected: BackendXPCGeneration, request: UUID, connection: UUID
    ) async -> BackendXPCResult {
        guard expected == generation else { return .failed(.staleGeneration) }
        guard let binding = rustViewerBindings[operation.address], binding.connection == connection else { return .failed(.expiredReference) }
        guard let rustFixture, let credential = installedConnection?.credential else { return .failed(.signedOut) }
        guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
        do { try checkRustViewer(binding) }
        catch {
            clearRustViewer(binding)
            return .failed(error as? BackendXPCFailure ?? .unavailable)
        }
        let result = await withCheckedContinuation { reply in
            rustFixture.submitViewerWrite(
                operation.operation, binding: binding.id, generation: expected,
                request: request, connection: connection, reply: reply
            )
        }
        if case .failed(.signedOut) = result { await reject(credential) }
        guard case .written(let value, _) = result else { return result }
        guard case .viewer(let writeResult) = value, operation.accepts(writeResult),
              expected == generation, rustViewerBindings[binding.address] == binding else { return .failed(.uncertain(command: request)) }
        do {
            try checkRustViewer(binding)
            try publish(.invalidation, scope: operation.invalidation, generation: expected)
            return result
        } catch { return .failed(.uncertain(command: request)) }
    }

    private func readRustViewer(
        _ operation: BackendXPCViewerRead, generation expected: BackendXPCGeneration, request: UUID, connection: UUID
    ) async -> BackendXPCResult {
        guard expected == generation else { return .failed(.staleGeneration) }
        guard let binding = rustViewerBindings[operation.address], binding.connection == connection else { return .failed(.expiredReference) }
        guard let rustFixture, let credential = installedConnection?.credential else { return .failed(.signedOut) }
        guard !consumeCancellation(RequestKey(connection: connection, request: request)) else { return .failed(.cancelled) }
        do { try checkRustViewer(binding) }
        catch {
            clearRustViewer(binding)
            return .failed(error as? BackendXPCFailure ?? .unavailable)
        }
        let result = await withCheckedContinuation { reply in
            rustFixture.submitViewer(
                operation, binding: binding.id, generation: expected, request: request, connection: connection, reply: reply
            )
        }
        if case .failed(.signedOut) = result { await reject(credential) }
        guard expected == generation else { return .failed(.staleGeneration) }
        do {
            try checkConnection(connection)
#if RUST_ONLY_BACKEND
            if case .failed(.cancelled) = result { return result }
#else
            if fixtureMode != .viewerConversation, case .failed(.cancelled) = result { return result }
#endif
            guard rustViewerBindings[binding.address] == binding else { throw BackendXPCFailure.expiredReference }
            try checkRustViewer(binding)
            return result
        } catch {
            clearRustViewer(binding)
            return .failed(error as? BackendXPCFailure ?? .unavailable)
        }
    }

    func currentRustViewer(_ address: BackendXPCAddress, connection: UUID) -> UUID? {
#if !RUST_ONLY_BACKEND
        guard fixtureMode == .production else { return nil }
#endif
        guard let binding = rustViewerBindings[address], binding.connection == connection,
              (try? checkRustViewer(binding)) != nil else { return nil }
        return binding.id
    }

    private func checkRustViewer(_ binding: RustViewerBinding) throws {
        try checkConnection(binding.connection)
        guard binding.generation == generation else { throw BackendXPCFailure.staleGeneration }
        if let reference = binding.reference {
            guard case .dashboard = reference.scope,
                  let subscription = binding.subscription, let subscriber = subscriptions[subscription],
                  subscriber.connection == binding.connection,
                  subscriber.scope == reference.scope else { throw BackendXPCFailure.expiredReference }
            try validate(reference)
        }
    }

    private func clearRustViewer(_ binding: RustViewerBinding) {
        guard rustViewerBindings[binding.address] == binding else { return }
        rustViewerBindings[binding.address] = nil
        rustFixture?.clearViewer(binding: binding.id, connection: binding.connection)
    }

#if !RUST_ONLY_BACKEND
    private func dispatchRustDashboardLifecycle(_ request: BackendXPCRequest, connection: UUID) async -> BackendXPCResult {
        let key = RequestKey(connection: connection, request: request.id)
        do {
            switch request.operation {
            case .configure(let change, let expected):
                guard expected == generation else { throw BackendXPCFailure.staleGeneration }
                return try configureRustDashboard(change, connection: connection)
            case .refresh(let category, let expected, let afterMutation):
                guard expected == generation else { throw BackendXPCFailure.staleGeneration }
                guard !afterMutation, let configuration, configuration.category == category else {
                    throw BackendXPCFailure.unavailable
                }
                guard !consumeCancellation(key) else { throw BackendXPCFailure.cancelled }
                guard rustDashboardWork == nil else { return .acknowledged }
                let work = RustDashboardWork(key: key, generation: generation, listing: rustDashboardListing(configuration))
                rustDashboardWork = work
                return try await runRustDashboard(work)
            case .subscribe(let scope, let after):
                switch scope {
                case .dashboard, .status:
                    return .subscribed(try subscribe(scope, after: after, key: key))
                default: throw BackendXPCFailure.unavailable
                }
            case .next(let id, let cursor, let wait):
                guard let subscriber = subscriptions[id], subscriber.connection == connection else {
                    throw BackendXPCFailure.expiredReference
                }
                let batch = delivery(subscriber.scope, after: cursor)
                guard wait, batch == .events([]) else { return .delivery(batch) }
                return await waitForUpdate(id, after: cursor, key: key)
            case .unsubscribe(let id):
                if subscriptions[id]?.connection == connection {
                    if let binding = rustViewerBindings.values.first(where: { $0.subscription == id }) { clearRustViewer(binding) }
                    subscriptions.removeValue(forKey: id)
                    finishWaiting(id, failure: .cancelled)
                }
                return .acknowledged
            default:
                throw BackendXPCFailure.unavailable
            }
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch {
            return .failed(.unavailable)
        }
    }

    private func rustDashboardListing(_ configuration: BackendXPCConfiguration) -> BackendXPCRustDashboardListing {
        .init(
            category: configuration.category, pageSize: configuration.pageSize,
            repositories: configuration.category == .observed ? configuration.repositories.compactMap {
                $0.gitHubRepository?.fullName
            } : []
        )
    }

    private func configureRustDashboard(_ change: BackendXPCConfigurationChange, connection: UUID) throws -> BackendXPCResult {
        let listing = rustDashboardListing(change.configuration)
        _ = try RustBackendDashboardCodec.encode(.list(account: generation.account, listing), generation: generation)
        let previous = configured
        guard previous?.id != change.id || previous == change else { throw BackendXPCFailure.invalidMessage }
        if previous?.dashboardScope != change.dashboardScope
            || previous.map({ change.configuration.changesDashboardListing(from: $0.configuration) }) == true {
            // Cancel before changing the generation so no old page can advance or enter the catalog.
            if let work = rustDashboardWork {
                rustDashboardWork = nil
                _ = rustFixture?.cancel(request: work.key.request, connection: work.key.connection)
            }
            _ = advanceFeatureGeneration()
        }
        configured = change
        // A new configuration or an interrupted refresh starts once. A healthy
        // replacement peer replays the committed checkpoint without an HTTP read.
        if rustDashboardWork == nil,
           case .dashboard(.loading) = scopeState(.dashboard(listing.category)).snapshot {
            let work = RustDashboardWork(
                key: RequestKey(connection: connection, request: UUID()), generation: generation, listing: listing
            )
            rustDashboardWork = work
            Task { _ = try? await runRustDashboard(work) }
        }
        return .configured(cursor(.status, scopeState(.status).revision))
    }

    private func runRustDashboard(_ work: RustDashboardWork) async throws -> BackendXPCResult {
        defer { if rustDashboardWork == work { rustDashboardWork = nil } }
        let connection = work.key.connection
        try checkConnection(connection)
        guard work.generation == generation else { throw BackendXPCFailure.staleGeneration }
        guard rustDashboardWork == work, !consumeCancellation(work.key) else { throw BackendXPCFailure.cancelled }
        guard let rustFixture, let credential = installedConnection?.credential else { throw BackendXPCFailure.signedOut }
        let scope = BackendXPCScope.dashboard(work.listing.category)
        guard case .dashboard(let previous) = scopeState(scope).snapshot else { throw BackendXPCFailure.invalidMessage }
        try publish(.dashboard(.loading(lastGood: previous.rows)), scope: scope, generation: work.generation)
        let result = await withCheckedContinuation { reply in
            rustFixture.submitDashboard(
                .list(account: work.generation.account, work.listing), generation: work.generation,
                request: work.key.request, connection: connection, reply: reply
            )
        }
        // The reply encoder fences responses separately. State publication must
        // also belong to the same installed physical peer and dashboard scope.
        try checkConnection(connection)
        guard generation == work.generation else { throw BackendXPCFailure.staleGeneration }
        guard rustDashboardWork == work else { throw BackendXPCFailure.cancelled }
        let snapshot: BackendXPCDashboardSnapshot
        switch result {
        case .rustDashboard(.listing(let listing)): snapshot = listing
        case .failed(.signedOut):
            await reject(credential)
            throw BackendXPCFailure.signedOut
        case .failed(.cancelled):
            try publish(.dashboard(previous), scope: scope, generation: work.generation)
            throw BackendXPCFailure.cancelled
        case .failed(.throttled(let limit)): snapshot = .throttled(lastGood: previous.rows, throttle: limit)
        case .failed(let reason): snapshot = .stale(lastGood: previous.rows, reason: reason)
        default: throw BackendXPCFailure.invalidMessage
        }
        try publish(.dashboard(snapshot), scope: scope, generation: work.generation)
        return .acknowledged
    }
#endif

#endif

    /// A rejected credential ends the session. Reporting only a lost connection would make the app reconnect
    /// with the same credential.
    private func detachedFailure(_ connection: UUID) -> BackendXPCFailure {
        connection == rejectedConnection ? .signedOut : .disconnected
    }

    func checkConnection(_ connection: UUID) throws {
        guard connections[connection] != nil else { throw detachedFailure(connection) }
        guard requiresSessionInstallation else { return }
        guard let installedConnection, installedConnection.id == connection else {
            throw BackendXPCFailure.signedOut
        }
        do {
            try installedConnection.credential.session.checkCurrent(generation: generation.account)
        } catch {
            throw BackendXPCFailure.signedOut
        }
    }

#if !RUST_ONLY_BACKEND
    private func configure(_ change: BackendXPCConfigurationChange, connection: UUID) async throws -> BackendXPCResult {
        if configured?.id != change.id {
            let previous = configured
            let next = change.configuration
            configured = change
            let listingChanged = previous?.dashboardScope != change.dashboardScope
                || previous.map({ next.changesDashboardListing(from: $0.configuration) }) == true
            let dashboard: (retired: BackendXPCGeneration?, current: BackendXPCGeneration)?
            if listingChanged || previous?.configuration.pollInterval != next.pollInterval {
                dashboardTimer?.cancel()
                dashboardTimer = nil
                let retired = listingChanged ? advanceFeatureGeneration() : nil
                dashboard = (retired, generation)
            } else {
                dashboard = nil
            }
            let notifications: BackendXPCGeneration?
            if previous?.notificationScope != change.notificationScope
                || previous.map({ next.changesNotifications(from: $0.configuration) }) == true {
                notificationGeneration.configuration = change.notificationScope
                notificationGeneration.epoch += 1
                resetNotifications()
                notifications = notificationGeneration
            } else {
                notifications = nil
            }
            let pending = configurationPreparation?.task
            let task = Task { [weak self] in
                await pending?.value
                guard !Task.isCancelled else { return }
                await self?.activateSchedules(change, dashboard: dashboard, notifications: notifications)
            }
            configurationPreparation = ConfigurationPreparation(task: task)
        }
        let preparation = configurationPreparation
        await preparation?.task.value
        try checkConnection(connection)
        guard configured?.id == change.id else { throw BackendXPCFailure.staleGeneration }
        if let current = configurationPreparation {
            guard current.id == preparation?.id else { throw BackendXPCFailure.staleGeneration }
            configurationPreparation = nil
        }
        // The replacement peer has now supplied its current dashboard scope.
        if interruptedDashboard?.generation == generation, interruptedDashboard?.category == configuration?.category {
            interruptedDashboard?.configuredConnection = connection
            scheduleInterruptedDashboard()
        }
        let checkpoint = cursor(.status, scopeState(.status).revision)
        return .configured(checkpoint)
    }

    private func activateSchedules(
        _ change: BackendXPCConfigurationChange,
        dashboard: (retired: BackendXPCGeneration?, current: BackendXPCGeneration)?,
        notifications: BackendXPCGeneration?
    ) async {
        let configuration = change.configuration
        if let dashboard {
            if let retired = dashboard.retired { await runtime.retireConfiguration(retired) }
            if dashboard.current == generation, self.configuration?.pollInterval == configuration.pollInterval {
                dashboardTimer?.cancel()
                dashboardTimer = timer(.dashboard, interval: configuration.pollInterval, generation: dashboard.current)
            }
        }
        if let notifications, notifications.account == generation.account, signedIn {
            await runtime.configureNotifications(change, generation: notifications)
            if notifications == notificationGeneration, !configuration.notificationSubscriptions.isEmpty {
                notificationTimer = timer(.notifications, interval: configuration.pollInterval, generation: notifications)
            }
        }
    }

    private func timer(_ schedule: Schedule, interval: Int, generation expected: BackendXPCGeneration) -> Task<Void, Never> {
#if RUST_BACKEND_BRIDGE
        swiftScheduleTimers += 1
#endif
        tick(schedule, generation: expected)
        return Task { [weak self, sleep] in
            while !Task.isCancelled {
                do { try await sleep(schedule, .seconds(interval)) }
                catch { return }
                await self?.tick(schedule, generation: expected)
            }
        }
    }

    private func tick(_ schedule: Schedule, generation expected: BackendXPCGeneration) {
        switch schedule {
        case .dashboard:
            guard !Task.isCancelled, expected == generation,
                  let configuration, refreshing[configuration.category] == nil else { return }
            if interruptedDashboard == nil {
                Task { await refreshConfiguredDashboard(generation: expected) }
            } else {
                scheduleInterruptedDashboard()
            }
        case .notifications:
            pollNotifications(generation: expected)
        }
    }

    private func pollNotifications(generation expected: BackendXPCGeneration) {
        guard !Task.isCancelled, expected == notificationGeneration, let configuration,
              let installedConnection, (try? checkConnection(installedConnection.id)) != nil else { return }
        guard notificationRefresh == nil else { return }
        let credential = installedConnection.credential
        notificationRefresh = Task {
            defer { if expected == notificationGeneration { notificationRefresh = nil } }
            let events = try? await credential.session.withSession(generation: credential.account) { _ in
                try await BackendXPCSessionContext.$current.withValue(credential) {
                    try await BackendXPCSessionContext.$requestGeneration.withValue(expected) {
                        try await self.runtime.pollNotifications(configuration, generation: expected)
                    }
                }
            }
            guard let events, !Task.isCancelled, (try? checkConnection(installedConnection.id)) != nil else { return }
            for event in events { try? publish(event, generation: expected) }
        }
    }

    private func scheduleInterruptedDashboard() {
        guard let interrupted = interruptedDashboard, interrupted.generation == generation,
              let connection = interrupted.configuredConnection, connection == installedConnection?.id,
              requests[interrupted.owner] == nil, refreshing[interrupted.category] == nil else { return }
        Task { await refreshConfiguredDashboard(generation: interrupted.generation, interrupted: interrupted.owner) }
    }

    private func refreshConfiguredDashboard(
        generation expected: BackendXPCGeneration, interrupted owner: RequestKey? = nil
    ) async {
        guard expected == generation, let configuration, let installedConnection else { return }
        if let owner, interruptedDashboard?.owner != owner { return }
        let request = BackendXPCRequest(
            id: UUID(), version: BackendXPCVersionRange.current.maximum,
            operation: .refresh(configuration.category, generation: expected)
        )
        _ = await dispatch(request, connection: installedConnection.id)
    }

#endif
    private func recordPendingCancellation(_ id: UUID, connection: UUID) {
        var pending = pendingCancellation[connection, default: []]
        if pending.count == 128 { pending.removeFirst() }
        pending.append(id)
        pendingCancellation[connection] = pending
    }

    private func consumeCancellation(_ key: RequestKey) -> Bool {
        guard let index = pendingCancellation[key.connection]?.firstIndex(of: key.request) else { return false }
        pendingCancellation[key.connection]?.remove(at: index)
        return true
    }

    private func waitForUpdate(_ id: UUID, after: BackendXPCCursor?, key: RequestKey) async -> BackendXPCResult {
        if consumeCancellation(key) { return .failed(.cancelled) }
        guard waiters[id] == nil else { return .failed(.alreadySubmitted) }
        let timer = Task {
            do { try await Task.sleep(for: .seconds(8)) }
            catch { return }
            if waiters[id]?.key == key { finishWaiting(id) }
        }
        defer { timer.cancel() }
        return await withCheckedContinuation { waiters[id] = Waiter(key: key, after: after, continuation: $0) }
    }

    private func finishWaiting(_ id: UUID, failure: BackendXPCFailure? = nil) {
        guard let waiter = waiters.removeValue(forKey: id) else { return }
        if let failure {
            waiter.continuation.resume(returning: .failed(failure))
        } else if let subscriber = subscriptions[id] {
#if RUST_BACKEND_BRIDGE
            if usesRustScheduler, let configuration,
               subscriber.scope == .notifications || subscriber.scope == .dashboard(configuration.category) {
                do {
                    let (_, batch) = try schedulerDelivery(subscriber.scope, after: waiter.after, connection: subscriber.connection)
                    waiter.continuation.resume(returning: .delivery(batch))
                } catch {
                    waiter.continuation.resume(returning: .failed(error as? BackendXPCFailure ?? .unavailable))
                }
                return
            }
#endif
            waiter.continuation.resume(returning: .delivery(delivery(subscriber.scope, after: waiter.after)))
        } else {
            waiter.continuation.resume(returning: .failed(.expiredReference))
        }
    }

#if !RUST_ONLY_BACKEND
    private func perform(
        _ request: BackendXPCRequest, connection: UUID, generation expected: BackendXPCGeneration
    ) async throws -> BackendXPCResult {
        let key = RequestKey(connection: connection, request: request.id)
        if consumeCancellation(key) { throw BackendXPCFailure.cancelled }
        guard requests[key] == nil else { throw BackendXPCFailure.alreadySubmitted }
        guard requests.count < 128 else { throw BackendXPCFailure.capacityExceeded }
        let reference: BackendXPCReference?
        switch request.operation {
        case .read(let read, _): reference = read.reference
        case .write(let write, _): reference = write.reference
        default: reference = nil
        }
        if let reference { try validate(reference) }
        if request.operation.isWrite {
            guard !writes.contains(request.id) else { throw BackendXPCFailure.alreadySubmitted }
            guard writes.count < writeLimit else { throw BackendXPCFailure.capacityExceeded }
            writes.insert(request.id)
        }
        let category: BackendXPCDashboardCategory?
        if case .refresh(let current, _, let afterMutation) = request.operation {
            let interrupted = interruptedDashboard?.category == current ? interruptedDashboard : nil
            if let interrupted, interrupted.configuredConnection != connection { return .acknowledged }
            if refreshing[current] != nil {
                if afterMutation { refreshAfterCurrent.insert(current) }
                if configuration != nil { return .acknowledged }
                throw BackendXPCFailure.alreadySubmitted
            }
            // Transfer checkpoint ownership before a second disconnect can interrupt the replacement.
            refreshing[current] = DashboardRefresh(owner: key, generation: expected, loadingRevision: interrupted?.loadingRevision)
            if interrupted != nil { interruptedDashboard = nil }
            category = current
        } else {
            category = nil
        }
        let credential = installedConnection?.credential
        let task = Task {
#if DEBUG
            if category != nil { await dashboardReadGate?() }
#endif
            guard let credential else { return await run(request, key: key, generation: expected) }
            do {
                return try await credential.session.withSession(generation: credential.account) { _ in
                    await BackendXPCSessionContext.$current.withValue(credential) {
                        await BackendXPCSessionContext.$requestGeneration.withValue(expected) {
                            await self.run(request, key: key, generation: expected)
                        }
                    }
                }
            } catch {
                return .failed(request.operation.isWrite ? .uncertain(command: request.id) : .cancelled)
            }
        }
        requests[key] = task
        let result = await task.value
        requests.removeValue(forKey: key)
        if let category, refreshing[category]?.owner == key {
            refreshing.removeValue(forKey: category)
            let refreshPending = refreshAfterCurrent.remove(category) != nil
            if interruptedDashboard?.owner == key {
                scheduleInterruptedDashboard()
            } else if refreshPending {
                Task { await refreshConfiguredDashboard(generation: expected) }
            }
        }
        if request.operation.isWrite, (try? checkConnection(connection)) == nil || expected != generation || task.isCancelled {
            return .failed(.uncertain(command: request.id))
        }
        guard expected == generation else { return .failed(.staleGeneration) }
        guard !task.isCancelled else { return .failed(.cancelled) }
        try checkConnection(connection)
        if !request.operation.isWrite, let reference { try validate(reference) }
        return result
    }

    private func run(
        _ request: BackendXPCRequest, key: RequestKey, generation expected: BackendXPCGeneration
    ) async -> BackendXPCResult {
        do {
            try Task.checkCancellation()
            switch request.operation {
            case .read(let read, _):
                let value = try await runtime.read(read, generation: expected)
                guard read.accepts(value) else { return .failed(.invalidMessage) }
                return .read(value, generation: expected)
            case .write(let write, _):
                let value = try await runtime.write(write, id: request.id, generation: expected)
                guard write.accepts(value) else { return .failed(.uncertain(command: request.id)) }
                if expected == generation { try publish(.invalidation, scope: write.invalidation, generation: expected) }
                return .written(value, generation: expected)
            case .refresh(let category, _, _):
                let snapshot: BackendXPCDashboardSnapshot
                if let configuration, configuration.category == category {
                    snapshot = try await configuredSnapshot(configuration, key: key, generation: expected)
                } else {
                    snapshot = try await runtime.refresh(category, generation: expected)
                }
                try Task.checkCancellation()
                if !refreshAfterCurrent.contains(category) {
                    try publish(.dashboard(snapshot), scope: .dashboard(category), generation: expected)
                }
                return .acknowledged
            default:
                return .failed(.invalidMessage)
            }
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch let failure as BackendXPCDashboardFailure {
            return .failed(.dashboard(failure))
        } catch let failure as BackendXPCSettingsFailure {
            return .failed(.settings(failure))
        } catch let failure as BackendXPCActionsFailure {
            return .failed(.actions(failure))
        } catch {
            if request.operation.isWrite { return .failed(.uncertain(command: request.id)) }
            return .failed(error is CancellationError ? .cancelled : .unavailable)
        }
    }

    private func configuredSnapshot(
        _ configuration: BackendXPCConfiguration, key: RequestKey, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        let scope = BackendXPCScope.dashboard(configuration.category)
        let rows: [BackendXPCDashboardRow]
        if case .dashboard(let current) = scopeState(scope).snapshot { rows = current.rows }
        else { rows = [] }
        try publish(.dashboard(.loading(lastGood: rows)), scope: scope, generation: generation)
        if refreshing[configuration.category]?.owner == key {
            refreshing[configuration.category]?.loadingRevision = scopeState(scope).revision
        }
        do {
            return try await runtime.refresh(configuration, generation: generation)
        } catch is CancellationError {
            throw CancellationError()
        } catch BackendXPCFailure.throttled(let throttle) {
            // The read coordinator owns HTTP eligibility. Keep the existing polling cadence.
            return .throttled(lastGood: rows, throttle: throttle)
        } catch let failure as BackendXPCFailure {
            return .stale(lastGood: rows, reason: failure)
        } catch {
            return .stale(lastGood: rows, reason: .unavailable)
        }
    }
#endif
}
