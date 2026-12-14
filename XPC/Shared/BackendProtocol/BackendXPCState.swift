import Foundation

/// Owns the service checkpoints, subscriptions and request fences independently of connection lifetime.
actor BackendXPCState {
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

    private struct InstalledConnection {
        let id: UUID
        let credential: BackendXPCSessionContext
    }

    nonisolated let incarnation: UUID
    private(set) var generation = BackendXPCGeneration()
    private var signedIn = false
    private let runtime: any BackendXPCFeatureRuntime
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
    private var refreshing: [BackendXPCDashboardCategory: RequestKey] = [:]
    private var refreshAfterCurrent: Set<BackendXPCDashboardCategory> = []
    private var configuration: BackendXPCConfiguration?
    private var configurationChangeID: UUID?
    private var scheduler: Task<Void, Never>?
    private var rejectedAccount: UUID?
    private var notificationRefresh: Task<Void, Never>?
    private var dashboardSchedulingSuspended = false
    private let sleep: @Sendable (Duration) async throws -> Void
    // Receipts persist across connection loss. Saturation fails closed until the generation advances.
    private var writes: Set<UUID> = []
    private let writeLimit = 16_384

    init(
        runtime: any BackendXPCFeatureRuntime, historyLimit: Int = 64, requiresSessionInstallation: Bool = false,
        incarnation: UUID = UUID(),
        sleep: @escaping @Sendable (Duration) async throws -> Void = { try await Task.sleep(for: $0) }
    ) {
        self.runtime = runtime
        self.historyLimit = min(max(1, historyLimit), 64)
        self.requiresSessionInstallation = requiresSessionInstallation
        self.incarnation = incarnation
        self.sleep = sleep
    }

    deinit {
        scheduler?.cancel()
        notificationRefresh?.cancel()
    }

    func attach(_ connection: UUID) throws {
        guard connections.count < 16, connectionSequence < .max else { throw BackendXPCFailure.capacityExceeded }
        connectionSequence += 1
        connections[connection] = connectionSequence
    }

    func install(
        _ installation: XPCSessionMaterial.Installation, on session: XPCServiceSession, connection: UUID
    ) async -> Bool {
        let account = installation.generation
        let credential = BackendXPCSessionContext(session: session, account: account)
        guard requiresSessionInstallation, account != rejectedAccount,
              let sequence = connections[connection], sequence > lastInstallation,
              session.install(installation, onExpiry: { [weak self, weak session] in
                  guard let session else { return }
                  await self?.reject(BackendXPCSessionContext(session: session, account: account))
              }) else { return false }
        if let previous = installedConnection { detach(previous.id) }
        lastInstallation = sequence
        installedConnection = InstalledConnection(id: connection, credential: credential)
        rejectedAccount = nil
        let previous = generation.account
        replaceAccountGeneration(account: account, signedIn: true)
        if previous != account { await runtime.retireAccount(previous) }
        return (try? checkConnection(connection)) != nil
    }

    func detach(_ connection: UUID) {
        connections.removeValue(forKey: connection)
        if installedConnection?.id == connection {
            installedConnection?.credential.session.invalidate()
            installedConnection = nil
            notificationRefresh?.cancel()
        }
        pendingCancellation.removeValue(forKey: connection)
        for id in subscriptions.keys.filter({ subscriptions[$0]?.connection == connection }) {
            subscriptions.removeValue(forKey: id)
            finishWaiting(id, failure: .disconnected)
        }
        for (key, work) in requests where key.connection == connection {
            work.cancel()
        }
    }

    @discardableResult
    func replaceAccountGeneration(account: UUID = UUID(), signedIn: Bool = false) -> BackendXPCGeneration {
        if account == generation.account, signedIn == self.signedIn { return generation }
        self.signedIn = signedIn
        configuration = nil
        configurationChangeID = nil
        scheduler?.cancel()
        scheduler = nil
        generation = BackendXPCGeneration(account: account, epoch: generation.epoch + 1)
        reset()
        return generation
    }

    @discardableResult
    func replaceConfigurationGeneration() async -> BackendXPCGeneration {
        let previous = generation
        let diagnostics = scopeState(.diagnostics).snapshot
        generation.configuration = UUID()
        generation.epoch += 1
        let current = generation
        reset()
        scopes[.diagnostics] = ScopeState(snapshot: diagnostics)
        await runtime.retireConfiguration(previous)
        return current
    }

    private func reset() {
        scopes.removeAll()
        writes.removeAll()
        refreshing.removeAll()
        refreshAfterCurrent.removeAll()
        notificationRefresh?.cancel()
        notificationRefresh = nil
        for work in requests.values { work.cancel() }
        for id in Array(waiters.keys) { finishWaiting(id) }
    }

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
        guard expected == generation else { throw BackendXPCFailure.staleGeneration }
        guard signedIn else { throw BackendXPCFailure.signedOut }
        try append(.notification(occurrence), scope: .notifications)
    }

    func publish(
        _ diagnostic: BackendXPCDiagnostic, credential: BackendXPCSessionContext, generation expected: BackendXPCGeneration
    ) throws {
        guard expected == generation, let installedConnection,
              installedConnection.credential.session === credential.session else { return }
        try checkConnection(installedConnection.id)
        try append(.diagnostic(diagnostic), scope: .diagnostics)
    }

    func reject(_ credential: BackendXPCSessionContext) async {
        guard let installedConnection, installedConnection.credential.session === credential.session,
              generation.account == credential.account else { return }
        rejectedAccount = credential.account
        detach(installedConnection.id)
        replaceAccountGeneration(account: credential.account)
        await runtime.retireAccount(credential.account)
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
        BackendXPCCursor(incarnation: incarnation, generation: generation, scope: scope, revision: revision)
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
        let state = scopeState(scope)
        let checkpoint = cursor(scope, state.revision)
        subscriptions[id] = Subscriber(connection: key.connection, scope: scope)
        return BackendXPCSubscription(id: id, checkpoint: checkpoint, delivery: delivery(scope, after: after))
    }

    private func delivery(_ scope: BackendXPCScope, after: BackendXPCCursor?) -> BackendXPCDelivery {
        let state = scopeState(scope)
        let current = cursor(scope, state.revision)
        if scope == .notifications, let after, after.scope == scope, after.incarnation == incarnation,
           after.generation.account == generation.account, after.generation.epoch < generation.epoch,
           state.events.first?.cursor.revision == 1 {
            // A continuing subscriber can still read occurrences that arrived during the configuration change.
            return .snapshot(BackendXPCEvent(cursor: cursor(scope, 0), update: .snapshot(state.snapshot)))
        }
        let snapshot = BackendXPCDelivery.snapshot(BackendXPCEvent(cursor: current, update: .snapshot(state.snapshot)))
        guard let after, after.incarnation == incarnation, after.generation == generation,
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
        guard case .dashboard(let snapshot) = scopeState(reference.scope).snapshot,
              snapshot.rows.contains(where: { $0.reference == reference }) else {
            throw BackendXPCFailure.staleReference
        }
    }

    func dispatch(_ request: BackendXPCRequest, connection: UUID) async -> BackendXPCResult {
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
                    var pending = pendingCancellation[connection, default: []]
                    if pending.count == 128 { pending.removeFirst() }
                    pending.append(id)
                    pendingCancellation[connection] = pending
                }
                return .acknowledged
            case .refresh(_, let expected, _), .read(_, let expected), .write(_, let expected):
                guard expected == generation else { return .failed(.staleGeneration) }
                guard signedIn else { return .failed(.signedOut) }
                return try await perform(request, connection: connection, generation: expected)
            case .retireAccount, .readTransferChunk:
                return .failed(.invalidMessage)
            }
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch {
            return .failed(.unavailable)
        }
    }

    func checkConnection(_ connection: UUID) throws {
        guard connections[connection] != nil else { throw BackendXPCFailure.disconnected }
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

    private func configure(_ change: BackendXPCConfigurationChange, connection: UUID) async throws -> BackendXPCResult {
        if configurationChangeID != change.id {
            let next = change.configuration
            scheduler?.cancel()
            configuration = next
            configurationChangeID = change.id
            let configured = await replaceConfigurationGeneration()
            await runtime.configureNotifications(change, generation: configured)
            guard configured == generation else { throw BackendXPCFailure.staleGeneration }
            dashboardSchedulingSuspended = false
            scheduler = Task { [weak self, sleep] in
                while !Task.isCancelled {
                    await self?.tick(next, generation: configured)
                    do { try await sleep(.seconds(next.pollInterval)) }
                    catch { return }
                }
            }
        }
        try checkConnection(connection)
        let checkpoint = cursor(.status, scopeState(.status).revision)
        return .configured(checkpoint)
    }

    private func tick(_ configuration: BackendXPCConfiguration, generation expected: BackendXPCGeneration) {
        guard !Task.isCancelled, expected == generation,
              let installedConnection, (try? checkConnection(installedConnection.id)) != nil else { return }
        if !dashboardSchedulingSuspended {
            Task { await refreshConfiguredDashboard(generation: expected) }
        }
        guard notificationRefresh == nil else { return }
        let credential = installedConnection.credential
        notificationRefresh = Task {
            defer { if expected == generation { notificationRefresh = nil } }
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

    private func refreshConfiguredDashboard(generation expected: BackendXPCGeneration) async {
        guard expected == generation, let configuration, let installedConnection else { return }
        let request = BackendXPCRequest(
            id: UUID(), version: BackendXPCVersionRange.current.maximum,
            operation: .refresh(configuration.category, generation: expected)
        )
        _ = await dispatch(request, connection: installedConnection.id)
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
            waiter.continuation.resume(returning: .delivery(delivery(subscriber.scope, after: waiter.after)))
        } else {
            waiter.continuation.resume(returning: .failed(.expiredReference))
        }
    }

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
            if refreshing[current] != nil {
                if afterMutation { refreshAfterCurrent.insert(current) }
                if configuration != nil { return .acknowledged }
                throw BackendXPCFailure.alreadySubmitted
            }
            refreshing[current] = key
            category = current
        } else {
            category = nil
        }
        let credential = installedConnection?.credential
        let task = Task {
            guard let credential else { return await run(request, generation: expected) }
            do {
                return try await credential.session.withSession(generation: credential.account) { _ in
                    await BackendXPCSessionContext.$current.withValue(credential) {
                        await BackendXPCSessionContext.$requestGeneration.withValue(expected) {
                            await self.run(request, generation: expected)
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
        if let category, refreshing[category] == key {
            refreshing.removeValue(forKey: category)
            if refreshAfterCurrent.remove(category) != nil { Task { await refreshConfiguredDashboard(generation: expected) } }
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

    private func run(_ request: BackendXPCRequest, generation expected: BackendXPCGeneration) async -> BackendXPCResult {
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
                    snapshot = try await configuredSnapshot(configuration, generation: expected)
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
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        let scope = BackendXPCScope.dashboard(configuration.category)
        let rows: [BackendXPCDashboardRow]
        if case .dashboard(let current) = scopeState(scope).snapshot { rows = current.rows }
        else { rows = [] }
        try publish(.dashboard(.loading(lastGood: rows)), scope: scope, generation: generation)
        do {
            return try await runtime.refresh(configuration, generation: generation)
        } catch is CancellationError {
            throw CancellationError()
        } catch BackendXPCFailure.throttled(let throttle) {
            if generation == self.generation { dashboardSchedulingSuspended = true }
            return .throttled(lastGood: rows, throttle: throttle)
        } catch let failure as BackendXPCFailure {
            return .stale(lastGood: rows, reason: failure)
        } catch {
            return .stale(lastGood: rows, reason: .unavailable)
        }
    }
}
