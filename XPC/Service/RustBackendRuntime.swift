#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Owned by the backend state actor. Rust receives only IDs and bounded values.
final class RustBackendRuntime {
    private enum Mode: UInt64 {
        case user = 0, dashboard = 1, settings = 2, dashboardActions = 3, viewerActions = 4, viewerConversation = 5, scheduler = 6
        case integrated = 7

        var maximumEffects: Int { self == .settings || self == .integrated ? GH_BRIDGE_MAX_SETTINGS_ATTEMPTS : 8 }
        var ownsSchedules: Bool { self == .scheduler || self == .integrated }
    }

    typealias Reply = CheckedContinuation<BackendXPCResult, Never>
    typealias HTTPCompleted = @Sendable (UInt64, UUID, RustBackendHTTP.Response) -> Void
    typealias Wake = @Sendable (UUID) -> Void

    private struct Lease {
        let connection: UUID
        let account: UUID
        let session: XPCServiceSession
        let route: RustBackendHTTPRoute
#if !RUST_ONLY_BACKEND
        var port: UInt16 { route.port }
#endif
        let scope: GHBridgeScope
        let mode: Mode
        let readTransport: RustBackendReadTransport?
        let viewerFiles: Bool
        let actionsLogs: Bool
        let dashboardDetails: Bool
        let viewerFreshReads: Bool
        let actionsWrites: Bool
        let viewerWrites: Bool

        var supportsViewerBinding: Bool { viewerFiles || mode == .viewerActions || mode == .viewerConversation }
        var maximumEffects: Int {
            mode != .integrated && (dashboardDetails || actionsWrites) ? GH_BRIDGE_MAX_DASHBOARD_DETAILS_ATTEMPTS : mode.maximumEffects
        }
    }

    private struct Waiter {
        let tag: Int
        let request: UUID
        let connection: UUID
        let account: UUID
        let reply: Reply
        let dashboard: RustBackendDashboardCodec.Reply?
        let settings: (RustBackendSettingsCodec.Reply, BackendXPCGeneration)?
        let viewer: (UUID, RustBackendViewerFilesCodec.Reply, BackendXPCGeneration)?
        let actions: (reference: BackendXPCReference, binding: UUID?)?
        let log: (generation: BackendXPCGeneration, binding: UUID?)?
        let dashboardDetail: (RustBackendDashboardDetailsCodec.Reply, BackendXPCGeneration)?
        let actionsWrite: (RustBackendActionsWriteCodec.Command, BackendXPCGeneration)?
        let viewerWrite: (binding: UUID, reply: RustBackendViewerWriteCodec.Reply, generation: BackendXPCGeneration)?
    }

    private struct Effect {
        let connection: UUID
        let session: XPCServiceSession
        let cancel: @Sendable () -> Void
        let registration: UUID
        let observation: RustBackendHTTP.Observation?
        var cancelled = false
    }

    private struct LogSelection {
        let selection: BackendXPCActionsSelection
        let reference: BackendXPCReference
        let binding: UUID?
        let ticket: UInt64
    }

    private struct LogEffect {
        let connection: UUID
        let session: XPCServiceSession
        let response: Task<ActionsLogHTTPResponse, Error>
        let registration: UUID
        var cancelled = false
    }

    private let incarnation: UUID
    private let runtime: GHBridgeID
    private let onHTTP: HTTPCompleted
    private let onWake: Wake
    private var handle: OpaquePointer?
    private var lease: Lease?
    private var pending: [UInt64: Waiter] = [:]
    private var effects: [UInt64: Effect] = [:]
    private var logSelections: [LogSelection] = []
    private var logEffects: [UInt64: LogEffect] = [:]
    private var nextToken: UInt64 = 0
    private var schedulerTime: UInt64?
    private var schedulerQuery: (token: UInt64, reply: Result<Data, BackendXPCFailure>?)?
    private(set) var timersCreated: UInt64 = 0
    private var timer: (id: UUID, deadline: UInt64, work: Task<Void, Never>)?
    private static let bufferBytes = Int(GH_BRIDGE_MAX_SETTINGS_RESULT)
    /// A validated patch page is the largest event. A Checks page adds a short prefix to its body.
    private static let maximumEventBytes = Int(GH_BRIDGE_MAX_PATCH_BODY)
    private var buffer = Data(count: bufferBytes)
    private let settingsPlatform = RustBackendSettingsPlatform()
    private var viewerBindings: [UUID: UInt64] = [:]
    private var viewerPostsStarted: Set<UInt64> = []
    private var viewerTransfers = BackendXPCViewerPatchTransfers()
    private var viewerTransferRequests: [UUID: (binding: UUID, key: BackendXPCViewerPatchTransfers.Key)] = [:]

    init?(incarnation: UUID, onHTTP: @escaping HTTPCompleted, onWake: @escaping Wake) {
        self.incarnation = incarnation
        runtime = Self.identifier(incarnation)
        self.onHTTP = onHTTP
        self.onWake = onWake
        handle = gh_bridge_create(UInt32(GH_BRIDGE_VERSION), UInt32(MemoryLayout<GHBridgeCommand>.size),
                                  UInt32(MemoryLayout<GHBridgeEvent>.size), runtime)
        guard handle != nil else { return nil }
    }

    deinit { close() }

    var isAvailable: Bool { handle != nil }

#if RUST_ONLY_BACKEND
    func installGitHub(connection: UUID, account: UUID, session: XPCServiceSession) -> Bool {
        let scope = makeScope(account: account, connection: connection)
        let flags = UInt64(GH_BRIDGE_GITHUB_API_FLAG)
            | UInt64(GH_BRIDGE_ACTIONS_WRITES_FIXTURE_FLAG) | UInt64(GH_BRIDGE_ACTIONS_LOG_FIXTURE_FLAG)
            | UInt64(GH_BRIDGE_DASHBOARD_DETAILS_FIXTURE_FLAG) | UInt64(GH_BRIDGE_VIEWER_FRESH_READS_FIXTURE_FLAG)
            | UInt64(GH_BRIDGE_VIEWER_WRITES_FIXTURE_FLAG)
        guard apply(GH_BRIDGE_INSTALL, scope: scope, token: Mode.integrated.rawValue | flags) == GH_BRIDGE_OK else {
            return false
        }
        settingsPlatform.schedulerFields = true
        if lease?.connection != connection {
            logSelections.removeAll()
            viewerBindings.removeAll()
            clearViewerTransfers()
        }
        lease = Lease(
            connection: connection, account: account, session: session, route: .gitHub, scope: scope, mode: .integrated,
            readTransport: RustBackendReadTransport(), viewerFiles: true, actionsLogs: true, dashboardDetails: true,
            viewerFreshReads: true, actionsWrites: true, viewerWrites: true
        )
        drain()
        return isAvailable
    }

#else
    func install(
        connection: UUID, account: UUID, session: XPCServiceSession, endpoint: URL,
        dashboard: Bool, settings: Bool, viewerFiles: Bool, dashboardActions: Bool, viewerActions: Bool, actionsLogs: Bool,
        viewerConversation: Bool, dashboardDetails: Bool, viewerFreshReads: Bool = false, scheduler: Bool = false,
        actionsWrites: Bool = false, viewerWrites: Bool = false, integrated: Bool = false
    ) -> Bool {
        guard let port = XPCSessionMaterial.rustFixturePort(endpoint) else { return false }
        return install(connection: connection, account: account, session: session, route: .loopback(port),
                       dashboard: dashboard, settings: settings, viewerFiles: viewerFiles, dashboardActions: dashboardActions,
                       viewerActions: viewerActions, actionsLogs: actionsLogs, viewerConversation: viewerConversation,
                       dashboardDetails: dashboardDetails, viewerFreshReads: viewerFreshReads, scheduler: scheduler,
                       actionsWrites: actionsWrites, viewerWrites: viewerWrites, integrated: integrated)
    }

    func install(
        connection: UUID, account: UUID, session: XPCServiceSession, route: RustBackendHTTPRoute,
        dashboard: Bool, settings: Bool, viewerFiles: Bool, dashboardActions: Bool, viewerActions: Bool, actionsLogs: Bool,
        viewerConversation: Bool, dashboardDetails: Bool, viewerFreshReads: Bool, scheduler: Bool,
        actionsWrites: Bool, viewerWrites: Bool, integrated: Bool
    ) -> Bool {
        guard !route.isGitHub || (integrated && viewerFiles && actionsLogs && dashboardDetails && viewerFreshReads
                                   && actionsWrites && viewerWrites) else { return false }
        let scope = makeScope(account: account, connection: connection)
        let mode: Mode = if integrated { .integrated }
            else if scheduler { .scheduler }
            else if viewerConversation { .viewerConversation }
            else if viewerActions { .viewerActions }
            else if dashboardActions { .dashboardActions }
            else if settings { .settings }
            else { dashboard ? .dashboard : .user }
        guard !actionsLogs || [.dashboardActions, .viewerActions, .integrated].contains(mode) else { return false }
        guard !actionsWrites || [.dashboardActions, .viewerActions, .integrated].contains(mode) else { return false }
        guard !dashboardDetails || mode == .dashboardActions || integrated else { return false }
        guard !viewerFreshReads || mode == .viewerConversation || integrated, !viewerWrites || viewerFreshReads else { return false }
        var flags: UInt64 = 0
        if actionsWrites { flags |= UInt64(GH_BRIDGE_ACTIONS_WRITES_FIXTURE_FLAG) }
        if actionsLogs { flags |= UInt64(GH_BRIDGE_ACTIONS_LOG_FIXTURE_FLAG) }
        if dashboardDetails { flags |= UInt64(GH_BRIDGE_DASHBOARD_DETAILS_FIXTURE_FLAG) }
        if viewerFreshReads { flags |= UInt64(GH_BRIDGE_VIEWER_FRESH_READS_FIXTURE_FLAG) }
        if viewerWrites { flags |= UInt64(GH_BRIDGE_VIEWER_WRITES_FIXTURE_FLAG) }
        if route.isGitHub { flags |= UInt64(GH_BRIDGE_GITHUB_API_FLAG) }
        let instant: UInt64? = mode == .scheduler ? schedulerTime ?? 0 : nil
        guard apply(GH_BRIDGE_INSTALL, scope: scope, token: mode.rawValue | flags, code: UInt32(route.port), instant: instant)
                == GH_BRIDGE_OK else { return false }
        if mode.ownsSchedules {
            schedulerTime = instant
            settingsPlatform.schedulerFields = true
        }
        if lease?.connection != connection {
            logSelections.removeAll()
            viewerBindings.removeAll()
            clearViewerTransfers()
        }
        lease = Lease(
            connection: connection, account: account, session: session, route: route, scope: scope, mode: mode,
            readTransport: integrated ? RustBackendReadTransport() : nil,
            viewerFiles: viewerFiles, actionsLogs: actionsLogs, dashboardDetails: dashboardDetails,
            viewerFreshReads: viewerFreshReads, actionsWrites: actionsWrites, viewerWrites: viewerWrites
        )
        drain()
        return isAvailable
    }

#endif

    func detach(connection: UUID, rejected: Bool = false) {
        guard let lease, lease.connection == connection else { return }
        self.lease = nil
        logSelections.removeAll()
        viewerBindings.removeAll()
        clearViewerTransfers()
        _ = apply(rejected ? GH_BRIDGE_REJECT : GH_BRIDGE_DETACH, scope: lease.scope)
        drain()
    }

    func retire(account: UUID) {
        if lease?.account == account {
            lease = nil
            logSelections.removeAll()
            viewerBindings.removeAll()
            clearViewerTransfers()
        }
        _ = apply(GH_BRIDGE_RETIRE, scope: makeScope(account: account, connection: nil))
        drain()
    }

#if !RUST_ONLY_BACKEND
    func submit(request: UUID, connection: UUID, reply: Reply) {
        submit(request: request, connection: connection, tag: GH_BRIDGE_SUBMIT, reply: reply)
    }

    func submitDashboard(
        _ operation: BackendXPCRustDashboardOperation, generation: BackendXPCGeneration, request: UUID,
        connection: UUID, reply: Reply
    ) {
        do {
            let encoded = try RustBackendDashboardCodec.encode(operation, generation: generation)
            submit(request: request, connection: connection, tag: encoded.tag, data: encoded.bytes,
                   dashboard: encoded.reply, reply: reply)
        } catch {
            reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage))
        }
    }

#endif

    func submitSettings(
        _ operation: BackendXPCRead, generation: BackendXPCGeneration, request: UUID, connection: UUID, reply: Reply
    ) {
        do {
            let calendar = Calendar.current
            let encoded = try RustBackendSettingsCodec.encode(operation, calendar: calendar)
            submit(request: request, connection: connection, tag: GH_BRIDGE_SETTINGS_READ, data: encoded.bytes,
                   settings: (encoded.reply, generation, calendar), reply: reply)
        } catch {
            reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage))
        }
    }

    func submitActions(
        _ reference: BackendXPCReference, target: ActionsCheckTarget, generation: BackendXPCGeneration,
        request: UUID, connection: UUID, binding: UUID?, reply: Reply
    ) {
        do {
            if let binding, viewerBindings[binding] == nil { throw BackendXPCFailure.expiredReference }
            let encoded = try RustBackendActionsCodec.encode(reference, target: target, generation: generation,
                                                             viewer: binding != nil)
            let code = lease?.mode == .integrated && binding != nil ? encoded.code + 3 : encoded.code
            submit(request: request, connection: connection, tag: GH_BRIDGE_ACTIONS_DETAILS, code: code,
                   data: encoded.bytes, actions: (reference, binding), reply: reply)
        } catch {
            reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage))
        }
    }

    func submitActionsWrite(
        _ command: RustBackendActionsWriteCodec.Command, generation: BackendXPCGeneration,
        request: UUID, connection: UUID, reply: Reply
    ) {
        guard lease?.actionsWrites == true else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        submit(request: request, connection: connection, tag: GH_BRIDGE_ACTIONS_WRITE, code: command.code,
               data: command.bytes, actionsWrite: (command, generation), reply: reply)
    }

    func retireActionsWrites(_ generation: BackendXPCGeneration) {
        guard let lease, lease.actionsWrites, lease.account == generation.account else { return }
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        _ = apply(GH_BRIDGE_ACTIONS_WRITE, scope: lease.scope, code: 4, body: bytes)
        drain()
    }

    func submitDashboardDetail(
        _ read: BackendXPCDashboardRead, generation: BackendXPCGeneration, request: UUID, connection: UUID, reply: Reply
    ) {
        guard lease?.dashboardDetails == true else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        do {
            let (code, bytes, result) = try RustBackendDashboardDetailsCodec.encode(read, generation: generation)
            submit(request: request, connection: connection, tag: GH_BRIDGE_DASHBOARD_DETAILS, code: code, data: bytes,
                   dashboardDetail: (result, generation), reply: reply)
        } catch { reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage)) }
    }

    func cancelDashboardDetail() {
        guard let lease, lease.dashboardDetails,
              let entry = pending.values.first(where: { $0.dashboardDetail != nil && $0.connection == lease.connection })
        else { return }
        _ = cancel(request: entry.request, connection: lease.connection)
    }

    func cancelActions() {
        logSelections.removeAll()
        if let lease, lease.actionsLogs {
            _ = apply(GH_BRIDGE_ACTIONS_LOG, scope: lease.scope, code: UInt32(GH_BRIDGE_ACTIONS_LOG_CLEAR))
            drain()
        }
        guard let lease, lease.mode == .dashboardActions,
              let entry = pending.first(where: { $0.value.actions != nil && $0.value.connection == lease.connection })
        else { return }
        _ = cancel(request: entry.value.request, connection: lease.connection)
    }

    func submitLog(
        _ selection: BackendXPCActionsSelection, generation: BackendXPCGeneration, request: UUID,
        connection: UUID, binding: UUID?, reply: Reply
    ) {
        guard let lease, lease.actionsLogs, lease.connection == connection else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        guard (lease.mode == .integrated && binding == nil) || binding.map({ viewerBindings[$0] != nil }) == true,
              let issued = logSelections.first(where: {
            $0.selection == selection && $0.reference.generation == generation && $0.binding == binding
        }) else {
            reply.resume(returning: .failed(.expiredReference))
            return
        }
        var ticket = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &ticket)
        RustBackendDashboardCodec.append(generation.epoch, to: &ticket)
        withUnsafeBytes(of: issued.ticket.bigEndian) { ticket.append(contentsOf: $0) }
        submit(request: request, connection: connection, tag: GH_BRIDGE_ACTIONS_LOG, data: ticket,
               log: (generation, binding), reply: reply)
    }

    func logSelectionUsesViewer(_ selection: BackendXPCActionsSelection) -> Bool? {
        logSelections.first(where: { $0.selection == selection }).map { $0.binding != nil }
    }

#if !RUST_ONLY_BACKEND
    func bindViewer(
        _ reference: BackendXPCReference, binding: UUID, request: UUID, connection: UUID, reply: Reply
    ) {
        do {
            let encoded = try RustBackendDashboardCodec.encode(.resolve(reference), generation: reference.generation)
            submit(
                request: request, connection: connection, tag: GH_BRIDGE_VIEWER_FILES, data: encoded.bytes,
                viewer: (binding, .bind, reference.generation), reply: reply
            )
        } catch {
            reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage))
        }
    }

#endif

    func submitViewerWrite(
        _ operation: BackendXPCViewerWrite.Operation, binding: UUID, generation: BackendXPCGeneration,
        request: UUID, connection: UUID, reply: Reply
    ) {
        guard let lease, lease.viewerWrites, viewerBindings[binding] != nil else {
            reply.resume(returning: .failed(.expiredReference))
            return
        }
        do {
            let encoded = try RustBackendViewerWriteCodec.encode(operation, generation: generation, command: request)
            submit(
                request: request, connection: connection, tag: GH_BRIDGE_VIEWER_WRITE, code: encoded.code, data: encoded.bytes,
                viewerWrite: (binding, encoded.reply, generation), reply: reply
            )
        } catch { reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage)) }
    }

    func submitViewer(
        _ operation: BackendXPCViewerRead, binding: UUID, generation: BackendXPCGeneration,
        request: UUID, connection: UUID, reply: Reply
    ) {
        guard let lease, lease.supportsViewerBinding, lease.connection == connection,
              viewerBindings[binding] != nil else {
            reply.resume(returning: .failed(.expiredReference))
            return
        }
        do {
            if lease.viewerWrites, let encoded = try RustBackendViewerWriteCodec.encodeConfirmation(
                operation.operation, generation: generation, request: request
            ) {
                submit(
                    request: request, connection: connection, tag: GH_BRIDGE_VIEWER_WRITE, code: encoded.code, data: encoded.bytes,
                    viewerWrite: (binding, encoded.reply, generation), reply: reply
                )
                return
            }
            switch (lease.mode, operation.operation) {
            case (.integrated, .files), (.integrated, .patchPage), (.integrated, .checks), (.integrated, .fileText):
                break
            case (.viewerConversation, .files) where lease.viewerFreshReads:
                break
            case (.viewerConversation, _), (.integrated, _):
                let encoded = try RustBackendViewerConversationCodec.encode(
                    operation.operation, generation: generation, freshReads: lease.viewerFreshReads
                )
                submit(
                    request: request, connection: connection, tag: GH_BRIDGE_VIEWER_FILES, code: encoded.code, data: encoded.bytes,
                    viewer: (binding, .conversation(encoded.reply), generation), reply: reply
                )
                return
            case (.viewerActions, .checks), (.dashboard, .files), (.dashboard, .patchPage): break
            default: throw BackendXPCFailure.unavailable
            }
            if case .patchPage(let page, let offset) = operation.operation, offset != 0 {
                guard let address = operation.address.viewerAddress, (1...30).contains(page.number), offset > 0,
                      offset < BackendXPCViewerPatchPage.maximumBytes else { throw BackendXPCFailure.invalidMessage }
                let key = BackendXPCViewerPatchTransfers.Key(address: address, page: page, generation: generation)
                let chunk = try viewerTransfers.next(key, offset: offset)
                trackViewerTransfer(key, binding: binding, request: request, chunk: chunk)
                reply.resume(returning: .read(.viewer(.patchPage(chunk)), generation: generation))
                return
            }
            let encoded = try RustBackendViewerFilesCodec.encode(operation, generation: generation)
            submit(
                request: request, connection: connection, tag: GH_BRIDGE_VIEWER_FILES, code: encoded.code, data: encoded.bytes,
                viewer: (binding, encoded.reply, generation), reply: reply
            )
        } catch {
            reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage))
        }
    }

    func bindViewer(
        address: BackendXPCAddress, generation: BackendXPCGeneration, binding: UUID,
        request: UUID, connection: UUID, reply: Reply
    ) {
        guard lease?.route.isGitHub == true else {
            reply.resume(returning: .failed(.denied))
            return
        }
        do {
            let bytes = try RustBackendViewerFilesCodec.address(address, generation: generation)
            submit(request: request, connection: connection, tag: GH_BRIDGE_VIEWER_FILES,
                   code: UInt32(GH_BRIDGE_VIEWER_BIND_ADDRESS), data: bytes, viewer: (binding, .bind, generation), reply: reply)
        } catch { reply.resume(returning: .failed(error as? BackendXPCFailure ?? .invalidMessage)) }
    }

    func clearViewer(binding: UUID, connection: UUID) {
        guard let lease, lease.connection == connection, let slot = viewerBindings.removeValue(forKey: binding) else { return }
        if lease.mode == .integrated { logSelections.removeAll { $0.binding == binding } }
        else { logSelections.removeAll() }
        var body = Data()
        if lease.route.isGitHub {
            withUnsafeBytes(of: slot.bigEndian) { body.append(contentsOf: $0) }
            for (request, transfer) in viewerTransferRequests.filter({ $0.value.binding == binding }) {
                viewerTransfers.retire(transfer.key)
                viewerTransferRequests[request] = nil
            }
            let work = pending.values.filter { $0.actions?.binding == binding || $0.log?.binding == binding }
            for waiter in work { _ = cancel(request: waiter.request, connection: connection) }
        } else {
            clearViewerTransfers()
        }
        _ = apply(GH_BRIDGE_VIEWER_FILES, scope: lease.scope, code: UInt32(GH_BRIDGE_VIEWER_CLEAR), body: body)
        drain()
    }

    private func trackViewerTransfer(
        _ key: BackendXPCViewerPatchTransfers.Key, binding: UUID, request: UUID, chunk: BackendXPCViewerPatchChunk
    ) {
        viewerTransferRequests = viewerTransferRequests.filter { $0.value.key != key && viewerTransfers.contains($0.value.key) }
        if chunk.nextOffset != nil { viewerTransferRequests[request] = (binding, key) }
    }

    private func clearViewerTransfers() {
        viewerTransfers = BackendXPCViewerPatchTransfers()
        viewerTransferRequests.removeAll()
    }

    private func submit(
        request: UUID, connection: UUID, tag: Int, code: UInt32 = 0, data: Data = Data(),
        dashboard: RustBackendDashboardCodec.Reply? = nil,
        settings: (RustBackendSettingsCodec.Reply, BackendXPCGeneration, Calendar)? = nil,
        viewer: (UUID, RustBackendViewerFilesCodec.Reply, BackendXPCGeneration)? = nil,
        actions: (reference: BackendXPCReference, binding: UUID?)? = nil,
        log: (generation: BackendXPCGeneration, binding: UUID?)? = nil,
        dashboardDetail: (RustBackendDashboardDetailsCodec.Reply, BackendXPCGeneration)? = nil,
        actionsWrite: (RustBackendActionsWriteCodec.Command, BackendXPCGeneration)? = nil,
        viewerWrite: (UUID, RustBackendViewerWriteCodec.Reply, BackendXPCGeneration)? = nil, reply: Reply
    ) {
        guard let lease, lease.connection == connection, isAvailable,
              viewer == nil || lease.supportsViewerBinding else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        let mode: Mode = if tag == GH_BRIDGE_SCHEDULER { .scheduler }
            else if let actions { actions.binding == nil ? .dashboardActions : .viewerActions }
            else if let log { log.binding == nil ? .dashboardActions : .viewerActions }
            else if dashboardDetail != nil { .dashboardActions }
            else if actionsWrite != nil { lease.mode }
            else if viewerWrite != nil { .viewerConversation }
            else if lease.mode == .viewerActions && (viewer != nil || dashboard != nil) { .viewerActions }
            else if lease.mode == .viewerConversation && (viewer != nil || dashboard != nil) { .viewerConversation }
            else if dashboard != nil && lease.mode == .dashboardActions { .dashboardActions }
            else if settings != nil { .settings }
            else if dashboard != nil || viewer != nil { .dashboard }
            else { .user }
        guard lease.mode == mode || lease.mode == .integrated else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        guard !pending.values.contains(where: { $0.request == request && $0.connection == connection }) else {
            reply.resume(returning: .failed(.alreadySubmitted))
            return
        }
        guard effects.count + logEffects.count < lease.maximumEffects, nextToken < .max else {
            reply.resume(returning: .failed(.capacityExceeded))
            return
        }
        nextToken += 1
        let body: Data
        let bindsViewer = if case .bind? = viewer?.1 { true } else { false }
        if lease.route.isGitHub, !bindsViewer, let binding = viewer?.0 ?? viewerWrite?.0 {
            guard let slot = viewerBindings[binding] else {
                reply.resume(returning: .failed(.expiredReference))
                return
            }
            body = withUnsafeBytes(of: slot.bigEndian) { Data($0) } + data
        } else {
            body = data
        }
        settingsPlatform.calendars[nextToken] = settings?.2
        if actions != nil || actionsWrite != nil || viewerWrite != nil { settingsPlatform.detailFields.insert(nextToken) }
        if viewerWrite != nil { settingsPlatform.viewerWriteFields.insert(nextToken) }
        if dashboardDetail != nil {
            settingsPlatform.detailFields.insert(nextToken)
            settingsPlatform.dashboardDetailFields.insert(nextToken)
        }
        if case .checks? = viewer?.1 { settingsPlatform.detailFields.insert(nextToken) }
        if case .conversation? = viewer?.1 { settingsPlatform.detailFields.insert(nextToken) }
        let result = apply(tag, scope: lease.scope, token: nextToken, code: code, body: body)
        guard result == GH_BRIDGE_OK else {
            settingsPlatform.calendars[nextToken] = nil
            settingsPlatform.detailFields.remove(nextToken)
            settingsPlatform.viewerWriteFields.remove(nextToken)
            settingsPlatform.dashboardDetailFields.remove(nextToken)
            let failure: BackendXPCFailure
            switch Int(result) {
            case GH_BRIDGE_FULL: failure = .capacityExceeded
            case GH_BRIDGE_INVALID where mode != .user: failure = .invalidMessage
            default: failure = .unavailable
            }
            reply.resume(returning: .failed(failure))
            return
        }
        if let viewer, case .bind = viewer.1 { viewerBindings[viewer.0] = nextToken }
        pending[nextToken] = Waiter(
            tag: tag,
            request: request, connection: connection, account: lease.account, reply: reply, dashboard: dashboard,
            settings: settings.map { ($0.0, $0.1) }, viewer: viewer, actions: actions, log: log,
            dashboardDetail: dashboardDetail, actionsWrite: actionsWrite, viewerWrite: viewerWrite
        )
        drain()
    }

    var schedulerMilliseconds: UInt64 { schedulerTime ?? Self.now }
    var schedulerPendingHTTP: Int { effects.count }

    func schedulerRequest(_ code: Int, connection: UUID, body: Data = Data()) throws -> Data {
        guard let lease, lease.mode.ownsSchedules, lease.connection == connection else {
            throw BackendXPCFailure.signedOut
        }
        try lease.session.checkCurrent(generation: lease.account)
        guard nextToken < .max, schedulerQuery == nil else { throw BackendXPCFailure.capacityExceeded }
        nextToken += 1
        schedulerQuery = (nextToken, nil)
        defer { schedulerQuery = nil }
        switch Int(apply(GH_BRIDGE_SCHEDULER, scope: lease.scope, token: nextToken, code: UInt32(code), body: body)) {
        case GH_BRIDGE_OK: break
        case GH_BRIDGE_INVALID: throw BackendXPCFailure.invalidMessage
        case GH_BRIDGE_STALE: throw BackendXPCFailure.staleGeneration
        default: throw BackendXPCFailure.unavailable
        }
        drain()
        guard let reply = schedulerQuery?.reply else { throw BackendXPCFailure.unavailable }
        return try reply.get()
    }

#if !RUST_ONLY_BACKEND
    func schedulerWake(connection: UUID, milliseconds: UInt64) throws {
        guard let schedulerTime, milliseconds >= schedulerTime, milliseconds <= UInt64(Int64.max) else {
            throw BackendXPCFailure.invalidMessage
        }
        self.schedulerTime = milliseconds
        _ = try schedulerRequest(GH_BRIDGE_SCHEDULER_CLOCK, connection: connection)
    }

#endif

    func schedulerRefresh(
        request: UUID, connection: UUID, generation: BackendXPCGeneration, afterMutation: Bool, reply: Reply
    ) {
        submit(
            request: request, connection: connection, tag: GH_BRIDGE_SCHEDULER, code: UInt32(GH_BRIDGE_SCHEDULER_REFRESH),
            data: RustBackendSchedulerCodec.refresh(generation, afterMutation: afterMutation), reply: reply
        )
    }

    func cancel(request: UUID, connection: UUID) -> Bool {
        guard let lease, lease.connection == connection else { return false }
        if let transfer = viewerTransferRequests.removeValue(forKey: request) {
            viewerTransfers.retire(transfer.key)
            return true
        }
        guard let entry = pending.first(where: { $0.value.request == request && $0.value.connection == connection }) else {
            return false
        }
        if entry.value.viewer != nil && !lease.route.isGitHub { clearViewerTransfers() }
        _ = apply(GH_BRIDGE_CANCEL, scope: lease.scope, token: entry.key)
        drain()
        return true
    }

    func completed(attempt: UInt64, connection: UUID, response: RustBackendHTTP.Response) -> BackendXPCDiagnostic? {
        var observation: RustBackendHTTP.Observation?
        let viewerWrite = attempt & (1 << 62) != 0 && attempt & (1 << 63) == 0
        var tag = if viewerWrite { GH_BRIDGE_VIEWER_WRITE_HTTP }
            else if attempt & (1 << 63) != 0 { GH_BRIDGE_ACTIONS_WRITE_HTTP }
            else { GH_BRIDGE_HTTP }
        if let effect = logEffects[attempt] {
            guard effect.connection == connection else { return nil }
            logEffects[attempt] = nil
            effect.session.finishRequestTask(effect.registration)
            guard !effect.cancelled else { return nil }
            tag = GH_BRIDGE_ACTIONS_LOG_HTTP
        }
        if let effect = effects[attempt] {
            guard effect.connection == connection else { return nil }
            effects[attempt] = nil
            effect.session.finishRequestTask(effect.registration)
            guard !effect.cancelled else { return nil }
            observation = effect.observation
        }
        guard let lease, lease.connection == connection else { return nil }
        guard (try? lease.session.checkCurrent(generation: lease.account)) != nil else {
            if viewerWrite { detach(connection: connection) }
            return nil
        }
        let status = apply(tag, scope: lease.scope, token: attempt, code: response.code,
                           headers: response.headers, body: response.body)
        if status != GH_BRIDGE_OK, status != GH_BRIDGE_STALE {
            close()
            return nil
        }
        let viewerPost = viewerWrite && status == GH_BRIDGE_OK ? (attempt & ~(1 << 62), response.code) : nil
        drain(viewerPost: viewerPost)
        guard status == GH_BRIDGE_OK, let record = observation?.record(response) ?? response.diagnostic else { return nil }
        return BackendXPCDiagnostic(record)
    }

    func wake(_ id: UUID) {
        guard timer?.id == id, let lease else { return }
        timer = nil
        guard (try? lease.session.checkCurrent(generation: lease.account)) != nil else { return }
        _ = apply(GH_BRIDGE_WAKE, scope: lease.scope)
        drain()
    }

#if !RUST_ONLY_BACKEND
    func audit(swiftEntries: UInt64, dashboard: Bool = false) -> BackendXPCResult {
        guard let handle else { return .failed(.unavailable) }
        var state = GHBridgeState()
        guard gh_bridge_state(handle, &state) == GH_BRIDGE_OK else {
            close()
            return .failed(.unavailable)
        }
        let audit = BackendXPCRustFixtureAudit(
            entered: state.entered, attempts: state.attempts, terminal: state.terminal, swiftEntries: swiftEntries
        )
        return dashboard ? .rustDashboard(.audit(audit)) : .rustFixtureAudit(audit)
    }

#endif

    private func apply(
        _ tag: Int, scope: GHBridgeScope, token: UInt64 = 0, code: UInt32 = 0,
        headers: Data = Data(), body: Data = Data(), instant: UInt64? = nil, closeOnFatal: Bool = true
    ) -> UInt32 {
        guard let handle else { return UInt32(GH_BRIDGE_FATAL) }
        let status = headers.withUnsafeBytes { headerBytes in
            body.withUnsafeBytes { bodyBytes in
                var command = GHBridgeCommand(
                    scope: scope, token: token, instant_ms: instant ?? schedulerTime ?? Self.now,
                    unix_ms: UInt64(Date().timeIntervalSince1970 * 1000), tag: UInt32(tag), code: code,
                    headers: GHBridgeBytes(bytes: headerBytes.bindMemory(to: UInt8.self).baseAddress, count: UInt32(headers.count)),
                    body: GHBridgeBytes(bytes: bodyBytes.bindMemory(to: UInt8.self).baseAddress, count: UInt32(body.count))
                )
                return gh_bridge_apply_with_settings(handle, &command, { context, token, operation, first, second, output, capacity, result in
                    RustBackendSettingsPlatform.convert(context, token, operation, first, second, output, capacity, result)
                }, Unmanaged.passUnretained(settingsPlatform).toOpaque())
            }
        }
        if status == GH_BRIDGE_FATAL, closeOnFatal { close() }
        return status
    }

    private func drain(viewerPost: (token: UInt64, code: UInt32)? = nil) {
        guard let handle else { return }
        while true {
            var event = GHBridgeEvent()
            let status = buffer.withUnsafeMutableBytes { bytes in
                gh_bridge_next(handle, &event, bytes.bindMemory(to: UInt8.self).baseAddress, UInt32(bytes.count))
            }
            if status == GH_BRIDGE_EMPTY { break }
            if status == GH_BRIDGE_SMALL, event.count <= Self.maximumEventBytes {
                buffer = Data(count: Int(event.count))
                continue
            }
            guard status == GH_BRIDGE_OK, Self.equal(event.scope.runtime, runtime) else {
                close()
                return
            }
            switch Int(event.tag) {
            case GH_BRIDGE_START:
                start(event: event, data: buffer.prefix(Int(event.count)))
            case GH_BRIDGE_LARGE_START:
                start(event: event, data: buffer.prefix(Int(event.count)), maxBodyBytes: Int(GH_BRIDGE_MAX_LARGE_BODY))
            case GH_BRIDGE_PATCH_START:
                start(event: event, data: buffer.prefix(Int(event.count)), maxBodyBytes: Int(GH_BRIDGE_MAX_PATCH_BODY))
            case GH_BRIDGE_VIEWER_WRITE_START:
                start(event: event, data: buffer.prefix(Int(event.count)), viewerMutation: true)
                buffer.resetBytes(in: 0..<Int(event.count))
            case GH_BRIDGE_ACTIONS_WRITE_START:
                startActionsWrite(event: event, data: buffer.prefix(Int(event.count)))
                buffer.resetBytes(in: 0..<Int(event.count))
            case GH_BRIDGE_ACTIONS_LOG_START:
                startLog(event: event, data: buffer.prefix(Int(event.count)))
                buffer.resetBytes(in: 0..<Int(event.count))
            case GH_BRIDGE_ABORT:
                if var effect = effects[event.token] {
                    effect.cancelled = true
                    effects[event.token] = effect
                    effect.cancel()
                }
                if var effect = logEffects[event.token] {
                    effect.cancelled = true
                    logEffects[event.token] = effect
                    effect.response.cancel()
                }
            case GH_BRIDGE_TERMINAL:
                if schedulerQuery?.token == event.token {
                    guard let lease, Self.equal(event.scope.lease, lease.scope.lease),
                          Self.equal(event.scope.account, lease.scope.account) else {
                        close()
                        return
                    }
                    schedulerQuery?.reply = event.code == GH_BRIDGE_SUCCESS
                        ? .success(Data(buffer.prefix(Int(event.count)))) : .failure(.unavailable)
                } else if let waiter = pending[event.token] {
                    guard Self.equal(event.scope.lease, Self.identifier(waiter.connection)),
                          Self.equal(event.scope.account, Self.identifier(waiter.account)) else {
                        close()
                        return
                    }
                    pending[event.token] = nil
                    settingsPlatform.calendars[event.token] = nil
                    settingsPlatform.detailFields.remove(event.token)
                    settingsPlatform.viewerWriteFields.remove(event.token)
                    settingsPlatform.dashboardDetailFields.remove(event.token)
                    let postCode = viewerPost.flatMap { $0.token == event.token ? $0.code : nil }
                    let result = terminal(event: event, waiter: waiter, viewerPostCode: postCode)
                    viewerPostsStarted.remove(event.token)
                    if waiter.log != nil { buffer.resetBytes(in: 0..<Int(event.count)) }
                    waiter.reply.resume(returning: result)
                }
            default:
                close()
                return
            }
            guard self.handle == handle else { return }
        }
        if buffer.count > Self.bufferBytes { buffer = Data(count: Self.bufferBytes) }
        var state = GHBridgeState()
        guard gh_bridge_state(handle, &state) == GH_BRIDGE_OK else {
            close()
            return
        }
        if schedulerTime == nil { rearm(state.wake_ms) }
    }

    private func start(
        event: GHBridgeEvent, data: Data, maxBodyBytes: Int = Int(GH_BRIDGE_MAX_BODY), viewerMutation: Bool = false
    ) {
        guard let lease, Self.equal(lease.scope.lease, event.scope.lease),
              Self.equal(lease.scope.account, event.scope.account) else { return }
        let token = event.token
        let connection = lease.connection
        let completion: @Sendable (RustBackendHTTP.Response) -> Void =
            { [onHTTP] response in onHTTP(token, connection, response) }
        let registration = UUID()
        let shared = viewerMutation ? nil : lease.readTransport
        var http: URLSession?
        var bridgeFatal = false
        do {
            // Reserve a platform slot even for cancellation until its delegate has drained.
            guard effects.count < lease.maximumEffects, event.value <= data.count,
                  let target = String(data: data.prefix(Int(event.value)), encoding: .utf8) else {
                throw BackendXPCFailure.unavailable
            }
            let isPost = event.code == GH_BRIDGE_GRAPHQL_POST
            let fileComment = viewerMutation && event.code == GH_BRIDGE_VIEWER_FILE_COMMENT_POST
            let commentURL = fileComment ? RustBackendHTTPRoute.gitHubFileCommentTarget(target) : nil
            guard !viewerMutation || (lease.viewerWrites && (commentURL != nil || (isPost && target == "/graphql"))) else {
                throw BackendXPCFailure.denied
            }
#if RUST_ONLY_BACKEND
            guard let url = commentURL ?? RustBackendHTTPRoute.gitHubReadTarget(target, post: isPost) else {
                throw BackendXPCFailure.unavailable
            }
            let payload = data.dropFirst(Int(event.value))
            var request = RustBackendHTTPRoute.request(to: url)
#else
            let endpoint: URL?
            switch lease.mode {
            case .integrated where fileComment, .viewerConversation where fileComment:
                endpoint = lease.route.isGitHub ? commentURL :
                    commentURL.flatMap { _ in URL(string: "http://127.0.0.1:\(lease.port)" + target) }
            case .integrated where lease.route.isGitHub:
                endpoint = RustBackendHTTPRoute.gitHubReadTarget(target, post: isPost)
            case .integrated:
                endpoint = target == "/user" && !isPost ? URL(string: "http://127.0.0.1:\(lease.port)/user") :
                    RustBackendSettingsHTTP.url(target: target, post: isPost, port: lease.port)
                    ?? RustBackendDashboardDetailsCodec.loopbackURL(target: target, post: isPost, port: lease.port)
                    ?? RustBackendDashboardDetailsCodec.probeLoopbackURL(target: target, post: isPost, port: lease.port)
                    ?? RustBackendActionsCodec.loopbackURL(target: target, post: isPost, port: lease.port)
                    ?? RustBackendViewerFilesCodec.loopbackURL(target: target, post: isPost, port: lease.port)
            case .settings: endpoint = RustBackendSettingsHTTP.url(target: target, post: isPost, port: lease.port)
            case .dashboardActions where lease.dashboardDetails:
                endpoint = RustBackendDashboardDetailsCodec.loopbackURL(target: target, post: isPost, port: lease.port)
                    ?? RustBackendActionsCodec.loopbackURL(target: target, post: isPost, port: lease.port)
            case .dashboardActions, .viewerActions:
                endpoint = RustBackendActionsCodec.loopbackURL(target: target, post: isPost, port: lease.port)
            case .dashboard where lease.viewerFiles:
                endpoint = RustBackendViewerFilesCodec.loopbackURL(target: target, post: isPost, port: lease.port)
            case .scheduler where !isPost && Self.schedulerFixtureREST.contains(target):
                endpoint = URL(string: "http://127.0.0.1:\(lease.port)" + target)
            case .viewerConversation, .scheduler:
                endpoint = isPost && target == "/graphql" ? URL(string: "http://127.0.0.1:\(lease.port)/graphql") : nil
            case .dashboard: endpoint = target == "/graphql" ? URL(string: "http://127.0.0.1:\(lease.port)/graphql") : nil
            case .user: endpoint = target == "/user" ? URL(string: "http://127.0.0.1:\(lease.port)/user") : nil
            }
            guard let url = endpoint ?? (!lease.route.isGitHub && lease.actionsWrites && !isPost
                ? RustBackendActionsWriteCodec.coordinatedURL(target: target, port: lease.port) : nil) else { throw BackendXPCFailure.unavailable }
            let payload = data.dropFirst(Int(event.value))
            var request = lease.route.isGitHub ? RustBackendHTTPRoute.request(to: url) : URLRequest(url: url)
            if !lease.route.isGitHub && (
                lease.mode == .settings || lease.mode == .dashboardActions || lease.supportsViewerBinding ||
                (lease.mode == .scheduler && !isPost)
            ) {
                request.setValue("application/json", forHTTPHeaderField: "Accept")
            }
#endif
            switch Int(event.code) {
            case GH_BRIDGE_GRAPHQL_POST, GH_BRIDGE_VIEWER_FILE_COMMENT_POST:
                guard (isPost || fileComment), lease.mode != .user, !payload.isEmpty else {
                    throw BackendXPCFailure.invalidMessage
                }
                request.httpMethod = "POST"
                request.httpBody = Data(payload)
                request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            case GH_BRIDGE_NO_VALIDATOR where (lease.mode != .dashboard || lease.viewerFiles) && payload.isEmpty:
                request.httpMethod = "GET"
            case GH_BRIDGE_ETAG, GH_BRIDGE_MODIFIED:
                guard lease.mode != .dashboard || lease.viewerFiles, let validator = String(data: payload, encoding: .utf8) else {
                    throw BackendXPCFailure.invalidMessage
                }
                request.httpMethod = "GET"
                request.setValue(validator, forHTTPHeaderField: event.code == GH_BRIDGE_ETAG ? "If-None-Match" : "If-Modified-Since")
            default:
                throw BackendXPCFailure.invalidMessage
            }
            let observation = lease.mode == .integrated ? RustBackendHTTP.Observation(request) : nil
            let task = try lease.session.startRequestTask(generation: lease.account, id: registration) { material in
                request.setValue(try lease.route.authorization(material), forHTTPHeaderField: "Authorization")
                if let shared { return shared.task(with: request, maxBodyBytes: maxBodyBytes, completion: completion) }
                let dedicated = RustBackendHTTP(maxBodyBytes: maxBodyBytes, completion: completion).makeSession()
                http = dedicated
                let task = dedicated.dataTask(with: request)
                if viewerMutation {
                    let status = apply(GH_BRIDGE_VIEWER_POST_STARTED, scope: lease.scope, token: token, closeOnFatal: false)
                    bridgeFatal = status == GH_BRIDGE_FATAL
                    guard status == GH_BRIDGE_OK else {
                        task.cancel()
                        throw BackendXPCFailure.cancelled
                    }
                }
                return task
            }
            if viewerMutation { viewerPostsStarted.insert(token & ~(1 << 62)) }
            effects[token] = Effect(connection: connection, session: lease.session, cancel: { task.cancel() },
                                    registration: registration, observation: observation)
        } catch {
            http?.invalidateAndCancel()
            if bridgeFatal { close() }
            else { onHTTP(token, connection, .init(code: UInt32(GH_BRIDGE_HTTP_FAILURE))) }
        }
    }

#if !RUST_ONLY_BACKEND
    private static let schedulerFixtureREST: Set<String> = [
        "/repos/Example/Project/actions/runs/10",
        "/repos/Example/Project/actions/runs/10/attempts/2/jobs",
    ]

#endif

    private func startActionsWrite(event: GHBridgeEvent, data: Data) {
        guard let lease, lease.actionsWrites, Self.equal(lease.scope.lease, event.scope.lease),
              Self.equal(lease.scope.account, event.scope.account) else { return }
        let token = event.token
        let connection = lease.connection
        let delegate = RustBackendHTTP { [onHTTP] response in onHTTP(token, connection, response) }
        let registration = UUID()
        let http = delegate.makeSession()
        var bridgeFatal = false
        do {
            guard effects.count + logEffects.count < lease.maximumEffects, event.value <= data.count,
                  let direct = RustBackendActionsWriteCodec.Direct(rawValue: event.code),
                  let target = String(data: data.prefix(Int(event.value)), encoding: .utf8),
                  let request = direct.request(target: target, payload: data.dropFirst(Int(event.value)), route: lease.route)
            else { throw BackendXPCFailure.unavailable }
            let observation = lease.mode == .integrated ? RustBackendHTTP.Observation(request) : nil
            try direct.start(request, http: http, session: lease.session, account: lease.account, registration: registration, route: lease.route) {
                let status = apply(GH_BRIDGE_ACTIONS_POST_STARTED, scope: lease.scope, token: token, closeOnFatal: false)
                bridgeFatal = status == GH_BRIDGE_FATAL
                guard status == GH_BRIDGE_OK else { throw BackendXPCFailure.cancelled }
            }
            effects[token] = Effect(connection: connection, session: lease.session, cancel: { http.invalidateAndCancel() },
                                    registration: registration, observation: observation)
        } catch {
            http.invalidateAndCancel()
            if bridgeFatal { close() }
            else { onHTTP(token, connection, .init(code: UInt32(GH_BRIDGE_HTTP_FAILURE))) }
        }
    }

    private func startLog(event: GHBridgeEvent, data: Data) {
        guard let lease, lease.actionsLogs, Self.equal(lease.scope.lease, event.scope.lease),
              Self.equal(lease.scope.account, event.scope.account) else { return }
        let token = event.token
        let connection = lease.connection
        let registration = UUID()
        guard let leg = RustBackendActionsLogCodec.Leg(rawValue: event.code), event.value == leg.limit else { return close() }
        guard let request = RustBackendActionsLogCodec.request(leg: leg, bytes: data, route: lease.route) else {
            rejectLogStart(event, scope: lease.scope, code: GH_BRIDGE_ACTIONS_LOG_HTTP_REJECTED_ROUTE)
            return
        }
        do {
            guard effects.count + logEffects.count < lease.maximumEffects else { throw BackendXPCFailure.capacityExceeded }
            let observation = lease.mode == .integrated && leg == .api
                ? RustBackendHTTP.Observation(request, operation: "actionsJobLog") : nil
            let response = try URLSessionGitHubHTTPTransport.startBoundedActionsLogResponse(limit: leg.limit) { http in
                try lease.session.startRequestTask(generation: lease.account, id: registration) { material in
                    let authorization = try lease.route.authorization(material)
                    var outgoing = request
                    if leg == .api {
                        outgoing.setValue(authorization, forHTTPHeaderField: "Authorization")
                    }
                    return http.dataTask(with: outgoing)
                }
            }
            logEffects[token] = LogEffect(connection: connection, session: lease.session, response: response, registration: registration)
            Task { [onHTTP] in
                var result: RustBackendHTTP.Response
                switch await response.result {
                case .success(let value):
                    result = RustBackendActionsLogCodec.response(value, leg: leg)
                    result.diagnostic = observation?.record(.init(
                        code: UInt32(clamping: value.response.statusCode),
                        headers: RustBackendHTTP.encodeHeaders(value.response.allHeaderFields) ?? Data(), body: value.bytes
                    ))
                case .failure(let error):
                    result = .init(code: UInt32(
                        error is CancellationError ? GH_BRIDGE_ACTIONS_LOG_HTTP_CANCELLED : GH_BRIDGE_ACTIONS_LOG_HTTP_FAILURE
                    ))
                    if !(error is CancellationError) { result.diagnostic = observation?.record(result) }
                }
                onHTTP(token, connection, result)
            }
        } catch {
            rejectLogStart(event, scope: lease.scope, code: GH_BRIDGE_ACTIONS_LOG_HTTP_FAILURE)
        }
    }

    private func rejectLogStart(_ event: GHBridgeEvent, scope: GHBridgeScope, code: Int) {
        let status = apply(GH_BRIDGE_ACTIONS_LOG_HTTP, scope: scope, token: event.token, code: UInt32(code))
        if status != GH_BRIDGE_OK && status != GH_BRIDGE_STALE { close() }
    }

    private func terminal(event: GHBridgeEvent, waiter: Waiter, viewerPostCode: UInt32?) -> BackendXPCResult {
        let code = Int(event.code)
        if waiter.tag == GH_BRIDGE_SCHEDULER, code == GH_BRIDGE_SUCCESS {
            guard lease?.connection == waiter.connection, lease?.account == waiter.account else { return .failed(.cancelled) }
            return .acknowledged
        }
        if let (command, generation) = waiter.actionsWrite, code == GH_BRIDGE_ACTIONS_WRITE_OUTCOME {
            return RustBackendActionsWriteCodec.result(
                value: event.value, bytes: buffer.prefix(Int(event.count)), reply: command.reply,
                command: command.command, generation: generation
            )
        }
        if let write = waiter.viewerWrite {
            let postStarted = viewerPostsStarted.contains(event.token)
            let viewedPost: BackendXPCViewerFailure.FileViewedPost? = if write.reply == .fileViewed && postStarted {
                switch viewerPostCode {
                case UInt32(GH_BRIDGE_HTTP_FAILURE): .transport
                case UInt32(GH_BRIDGE_HTTP_OVERFLOW): .responseTooLarge
                case let code? where (300...599).contains(code): .httpStatus(Int(code))
                default: .noReceipt
                }
            } else {
                nil
            }
            let uncertain: BackendXPCResult = .failed(.uncertain(command: waiter.request, viewedPost: viewedPost))
            func gitHub(_ failure: BackendXPCViewerGitHubFailure) -> BackendXPCResult {
                let stage: BackendXPCViewerFailure.FileViewedStage? = if write.reply != .fileViewed {
                    nil
                } else if postStarted {
                    .mutation
                } else if case .httpStatus = failure {
                    .preflight
                } else {
                    nil
                }
                return .failed(.viewer(.gitHub(failure, viewedStage: stage)))
            }
            switch code {
            case GH_BRIDGE_SUCCESS:
                guard let lease, lease.viewerWrites, viewerBindings[write.binding] != nil,
                      lease.connection == waiter.connection, lease.account == waiter.account,
                      (try? lease.session.checkCurrent(generation: waiter.account)) != nil else {
                    return viewerPostsStarted.contains(event.token) ? uncertain : .failed(.cancelled)
                }
                do {
                    if write.reply.isConfirmation {
                        let result = try RustBackendViewerWriteCodec.decodeConfirmation(
                            write.reply, bytes: buffer.prefix(Int(event.count))
                        )
                        return .read(.viewer(result), generation: write.generation)
                    }
                    let result = try RustBackendViewerWriteCodec.decode(write.reply, bytes: buffer.prefix(Int(event.count)))
                    return .written(.viewer(result), generation: write.generation)
                } catch { return viewerPostsStarted.contains(event.token) ? uncertain : .failed(.invalidMessage) }
            case GH_BRIDGE_VIEWER_WRITE_UNCERTAIN: return uncertain
            case GH_BRIDGE_VIEWER_WRITE_ALREADY_SUBMITTED: return .failed(.alreadySubmitted)
            case GH_BRIDGE_VIEWER_WRITE_CAPACITY: return .failed(.capacityExceeded)
            case GH_BRIDGE_VIEWER_WRITE_UNAVAILABLE_COMMENT: return .failed(.viewer(.actionRejected(.unavailableComment)))
            case GH_BRIDGE_VIEWER_WRITE_STALE_COMMENT: return .failed(.viewer(.actionRejected(.staleComment)))
            case GH_BRIDGE_VIEWER_WRITE_EMPTY_COMMENT: return .failed(.viewer(.actionRejected(.emptyComment)))
            case GH_BRIDGE_VIEWER_WRITE_STALE_LIFECYCLE: return .failed(.viewer(.actionRejected(.staleLifecycle)))
            case GH_BRIDGE_VIEWER_WRITE_UNAVAILABLE_LIFECYCLE: return .failed(.viewer(.actionRejected(.unavailableLifecycle)))
            case GH_BRIDGE_VIEWER_STALE_METADATA: return .failed(.viewer(.actionRejected(.staleMetadata)))
            case GH_BRIDGE_VIEWER_UNAVAILABLE_METADATA: return .failed(.viewer(.actionRejected(.unavailableMetadata)))
            case GH_BRIDGE_VIEWER_REFUSED_MERGE: return .failed(.viewer(.actionRejected(.refusedMerge)))
            case GH_BRIDGE_VIEWER_MISSING_SCOPE: return Self.missingScope(event.value)
            case GH_BRIDGE_VIEWER_REVIEW_REJECTED:
                let reasons: [PRReviewRejection] = [.invalidContent, .staleRevision, .closed, .archived, .locked, .ownPullRequest]
                guard event.value < reasons.count else { return .failed(.invalidMessage) }
                return .failed(.viewer(.reviewRejected(reasons[Int(event.value)])))
            case GH_BRIDGE_VIEWER_REVISION_CHANGED: return .failed(.viewer(.diffRevisionChanged))
            case GH_BRIDGE_VIEWER_GRAPHQL_REJECTED:
                // Zero is the generic rejection. Viewed packs its reason, code and stage as
                // `viewed_graph_ql_value` does, and sends a validated request ID as the payload.
                guard event.value != 0 else { return .failed(.viewer(.gitHub(.graphQLRejected))) }
                let reasons: [BackendXPCViewerFailure.FileViewedReason] = [
                    .accessDenied, .targetUnavailable, .rejected, .oauthAppRestricted, .samlRequired, .ipNotAllowed
                ]
                let codes: [BackendXPCViewerFailure.FileViewedCode] = [
                    .forbidden, .unauthorized, .insufficientScopes, .notFound, .unprocessable
                ]
                let reason = Int(event.value & 0xFF) - 1
                let errorCode = Int(event.value >> 8 & 0xFF) - 1
                return .failed(.viewer(.fileViewedGraphQL(
                    stage: event.value >> 16 == 0 ? .preflight : .mutation,
                    reason: reasons.indices.contains(reason) ? reasons[reason] : .accessDenied,
                    code: codes.indices.contains(errorCode) ? codes[errorCode] : nil,
                    requestID: event.count == 0 ? nil : String(data: buffer.prefix(Int(event.count)), encoding: .utf8)
                )))
            case GH_BRIDGE_VIEWER_HTTP_STATUS: return gitHub(.httpStatus(Int(clamping: event.value)))
            case GH_BRIDGE_VIEWER_TRANSPORT: return gitHub(.transportUnavailable)
            case GH_BRIDGE_INVALID_RESPONSE: return gitHub(.invalidResponse)
            case GH_BRIDGE_PRIMARY, GH_BRIDGE_GRAPHQL_PRIMARY, GH_BRIDGE_SECONDARY:
                let bucket: BackendXPCThrottle.Bucket = code == GH_BRIDGE_SECONDARY ? .secondary : .graphQL
                return gitHub(.throttled(.init(
                    bucket: bucket, retryAt: Date(timeIntervalSince1970: Double(event.value) / 1000)
                )))
            default: break
            }
        }
        if let (reply, generation) = waiter.dashboardDetail {
            switch code {
            case GH_BRIDGE_SUCCESS:
                guard let lease, lease.dashboardDetails, lease.connection == waiter.connection, lease.account == waiter.account,
                      (try? lease.session.checkCurrent(generation: waiter.account)) != nil else { return .failed(.cancelled) }
                do {
                    let result = try RustBackendDashboardDetailsCodec.decode(reply, bytes: buffer.prefix(Int(event.count)))
                    return .read(.dashboard(result), generation: generation)
                } catch { return .failed(.invalidMessage) }
            case GH_BRIDGE_DASHBOARD_DETAILS_ERROR:
                return .failed(RustBackendDashboardDetailsCodec.failure(event.value, bytes: buffer.prefix(Int(event.count))))
            case GH_BRIDGE_UNAVAILABLE: return .failed(.dashboard(.unavailable))
            default: break
            }
        }
        if let log = waiter.log {
            switch code {
            case GH_BRIDGE_SUCCESS:
                guard let lease, lease.actionsLogs, lease.connection == waiter.connection, lease.account == waiter.account,
                      (lease.mode == .integrated && log.binding == nil) || log.binding.map({ viewerBindings[$0] != nil }) == true,
                      (try? lease.session.checkCurrent(generation: waiter.account)) != nil else { return .failed(.cancelled) }
                guard let preview = RustBackendActionsLogCodec.preview(buffer.prefix(Int(event.count))) else {
                    return .failed(.invalidMessage)
                }
                return .read(.actionsFeature(.jobLog(preview)), generation: log.generation)
            case GH_BRIDGE_ACTIONS_LOG_ERROR: return .failed(RustBackendActionsLogCodec.failure(event.value))
            case GH_BRIDGE_ACTIONS_CHANGED_HEAD: return .failed(.dashboard(.detail(.changedHead)))
            default: break
            }
        }
        if let (reference, binding) = waiter.actions {
            switch code {
            case GH_BRIDGE_SUCCESS:
                guard let lease, lease.mode == .integrated || lease.mode == (binding == nil ? .dashboardActions : .viewerActions),
                      binding == nil || binding.map({ viewerBindings[$0] != nil }) == true, lease.connection == waiter.connection,
                      lease.account == waiter.account,
                      (try? lease.session.checkCurrent(generation: waiter.account)) != nil else { return .failed(.cancelled) }
                do {
                    let selection = lease.actionsWrites
                        ? RustBackendActionsWriteCodec.selection(token: event.token, runtime: runtime, address: reference.address) : nil
                    let result = try RustBackendActionsCodec.decode(
                        Data(buffer.prefix(Int(event.count))), reference: reference, selection: selection
                    )
                    if lease.actionsLogs, event.value != 0, case .details(let selection, _) = result {
                        if logSelections.count == 256 { logSelections.removeFirst() }
                        logSelections.append(LogSelection(selection: selection, reference: reference, binding: binding, ticket: event.value))
                    }
                    return .read(.actionsFeature(result), generation: reference.generation)
                } catch {
                    return .failed(.invalidMessage)
                }
            case GH_BRIDGE_ACTIONS_UNSUPPORTED: return .failed(.actions(.diagnostics(.unsupportedCheck)))
            case GH_BRIDGE_ACTIONS_HTTP_STATUS: return .failed(.actions(.requestStatus(Int(clamping: event.value))))
            case GH_BRIDGE_ACTIONS_CHANGED_HEAD: return .failed(.dashboard(.detail(.changedHead)))
            case GH_BRIDGE_UNAVAILABLE: return .failed(.actions(.unavailable))
            default: break
            }
        }
        if let (binding, reply, generation) = waiter.viewer {
            guard viewerBindings[binding] != nil, let lease, lease.supportsViewerBinding,
                  lease.connection == waiter.connection,
                  lease.account == waiter.account,
                  (try? lease.session.checkCurrent(generation: waiter.account)) != nil else { return .failed(.cancelled) }
            switch code {
            case GH_BRIDGE_SUCCESS:
                do {
                    let bytes = Data(buffer.prefix(Int(event.count)))
                    switch reply {
                    case .bind:
                        guard bytes.isEmpty else { throw BackendXPCFailure.invalidMessage }
                        return .acknowledged
                    case .files:
                        return .read(.viewer(.files(try RustBackendViewerFilesCodec.files(bytes))), generation: generation)
                    case .fileText:
                        return .read(.viewer(.fileText(try RustBackendViewerFilesCodec.fileText(bytes))), generation: generation)
                    case .conversation(let operation):
                        let value = try RustBackendViewerConversationCodec.decode(operation, bytes: bytes)
                        return .read(.viewer(value), generation: generation)
                    case .checks(let address):
                        let page = try RustBackendViewerFilesCodec.checks(
                            bytes, address: address, generation: generation, incarnation: incarnation
                        )
                        return .read(.viewer(.checks(page)), generation: generation)
                    case .patch(let key):
                        let bytes = try RustBackendViewerFilesCodec.patch(bytes, commit: key.page.commit)
                        if !lease.route.isGitHub { clearViewerTransfers() }
                        let chunk = viewerTransfers.start(key, bytes: bytes)
                        trackViewerTransfer(key, binding: binding, request: waiter.request, chunk: chunk)
                        return .read(.viewer(.patchPage(chunk)), generation: generation)
                    }
                } catch {
                    return .failed(error as? BackendXPCFailure ?? .invalidMessage)
                }
            case GH_BRIDGE_VIEWER_MISSING_SCOPE: return Self.missingScope(event.value)
            case GH_BRIDGE_VIEWER_REVISION_CHANGED: return .failed(.viewer(.diffRevisionChanged))
            case GH_BRIDGE_VIEWER_CHECKS_CHANGED_HEAD: return .failed(.dashboard(.detail(.changedHead)))
            case GH_BRIDGE_VIEWER_GRAPHQL_REJECTED: return .failed(.viewer(.gitHub(.graphQLRejected)))
            case GH_BRIDGE_VIEWER_HTTP_STATUS: return .failed(.viewer(.gitHub(.httpStatus(Int(clamping: event.value)))))
            case GH_BRIDGE_VIEWER_TRANSPORT: return .failed(.viewer(.gitHub(.transportUnavailable)))
            case GH_BRIDGE_INVALID_RESPONSE: return .failed(.viewer(.gitHub(.invalidResponse)))
            default: break
            }
        }
        if let (reply, generation) = waiter.settings {
            if code == GH_BRIDGE_SUCCESS {
                guard let lease, lease.connection == waiter.connection, lease.account == waiter.account,
                      (try? lease.session.checkCurrent(generation: waiter.account)) != nil else { return .failed(.signedOut) }
                guard let result = try? RustBackendSettingsCodec.decode(reply, bytes: Data(buffer.prefix(Int(event.count)))) else {
                    return .failed(.invalidMessage)
                }
                return .read(result, generation: generation)
            }
            if case .settings(let feature) = reply {
                let reason: BackendXPCSettingsFailure.Reason?
                switch code {
                case GH_BRIDGE_SETTINGS_INVALID_REPOSITORY: reason = .invalidRepository
                case GH_BRIDGE_INVALID_RESPONSE: reason = .invalidResponse
                case GH_BRIDGE_SETTINGS_HTTP_STATUS: reason = .requestStatus(Int(clamping: event.value))
                case GH_BRIDGE_SETTINGS_ACCESS_DENIED:
                    let denials: [BackendXPCSettingsFailure.Denial] = [.oauthAppRestricted, .samlRequired, .ipNotAllowed]
                    reason = (1...3).contains(event.value) ? .denied(denials[Int(event.value) - 1]) : .requestStatus(403)
                case GH_BRIDGE_UNAVAILABLE: reason = .unavailable
                default: reason = nil
                }
                if let reason { return .failed(.settings(.init(feature: feature, reason: reason))) }
            }
        }
        switch code {
        case GH_BRIDGE_SUCCESS:
            let data = Data(buffer.prefix(Int(event.count)))
            guard let dashboard = waiter.dashboard else { return .rustFixtureRead(data) }
            guard let result = try? RustBackendDashboardCodec.decode(dashboard, bytes: data, incarnation: incarnation) else {
                return .failed(.invalidMessage)
            }
            return .rustDashboard(result)
        case GH_BRIDGE_CANCELLED: return .failed(.cancelled)
        case GH_BRIDGE_SIGNED_OUT: return .failed(.signedOut)
        case GH_BRIDGE_TOO_LARGE: return .failed(.responseTooLarge)
        case GH_BRIDGE_DENIED: return .failed(.denied)
        case GH_BRIDGE_INVALID_RESPONSE: return .failed(.invalidMessage)
        case GH_BRIDGE_STALE_REFERENCE: return .failed(.staleReference)
        case GH_BRIDGE_EXPIRED_REFERENCE: return .failed(.expiredReference)
        case GH_BRIDGE_PRIMARY, GH_BRIDGE_GRAPHQL_PRIMARY, GH_BRIDGE_SECONDARY:
            let bucket: BackendXPCThrottle.Bucket = event.code == GH_BRIDGE_PRIMARY ? .rest
                : event.code == GH_BRIDGE_GRAPHQL_PRIMARY ? .graphQL : .secondary
            return .failed(.throttled(.init(
                bucket: bucket,
                retryAt: Date(timeIntervalSince1970: Double(event.value) / 1000)
            )))
        default: return .failed(.unavailable)
        }
    }

    private static func missingScope(_ value: UInt64) -> BackendXPCResult {
        switch value {
        case 1: .failed(.viewer(.scopeMissing(.project)))
        case 2: .failed(.viewer(.scopeMissing(.readOrg)))
        default: .failed(.invalidMessage)
        }
    }

    private func rearm(_ deadline: UInt64) {
        if timer?.deadline == deadline { return }
        timer?.work.cancel()
        timer = nil
        guard deadline > 0 else { return }
        timersCreated += 1
        let id = UUID()
        let delay = deadline > Self.now ? deadline - Self.now : 0
        let work = Task { [onWake] in
            do { try await Task.sleep(for: .milliseconds(Int64(clamping: delay))) }
            catch { return }
            onWake(id)
        }
        timer = (id, deadline, work)
    }

    private func close() {
        let retired = handle
        handle = nil
        lease = nil
        viewerBindings.removeAll()
        clearViewerTransfers()
        timer?.work.cancel()
        timer = nil
        for effect in effects.values {
            effect.cancel()
            effect.session.finishRequestTask(effect.registration)
        }
        effects.removeAll()
        for effect in logEffects.values {
            effect.response.cancel()
            effect.session.finishRequestTask(effect.registration)
        }
        logEffects.removeAll()
        logSelections.removeAll()
        settingsPlatform.calendars.removeAll()
        settingsPlatform.detailFields.removeAll()
        settingsPlatform.viewerWriteFields.removeAll()
        settingsPlatform.dashboardDetailFields.removeAll()
        let waiters = pending
        pending.removeAll()
        for (token, waiter) in waiters {
            let failure: BackendXPCFailure = if viewerPostsStarted.contains(token) {
                .uncertain(command: waiter.request, viewedPost: waiter.viewerWrite?.reply == .fileViewed ? .noReceipt : nil)
            } else {
                .unavailable
            }
            waiter.reply.resume(returning: .failed(failure))
        }
        viewerPostsStarted.removeAll()
        if let retired { gh_bridge_destroy(retired) }
    }

    private func makeScope(account: UUID, connection: UUID?) -> GHBridgeScope {
        GHBridgeScope(runtime: Self.identifier(incarnation), account: Self.identifier(account),
                      lease: connection.map(Self.identifier) ?? GHBridgeID())
    }

    private static var now: UInt64 { DispatchTime.now().uptimeNanoseconds / 1_000_000 }

    private static func identifier(_ id: UUID) -> GHBridgeID {
        withUnsafeBytes(of: id.uuid) { bytes in
            GHBridgeID(high: UInt64(bigEndian: bytes.loadUnaligned(as: UInt64.self)),
                       low: UInt64(bigEndian: bytes.loadUnaligned(fromByteOffset: 8, as: UInt64.self)))
        }
    }

    private static func equal(_ lhs: GHBridgeID, _ rhs: GHBridgeID) -> Bool {
        lhs.high == rhs.high && lhs.low == rhs.low
    }
}
#endif
