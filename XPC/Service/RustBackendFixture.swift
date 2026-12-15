#if RUST_BACKEND_BRIDGE
import Foundation

/// Owned by the backend state actor. Rust receives only IDs and bounded values.
final class RustBackendFixture {
    typealias Reply = CheckedContinuation<BackendXPCResult, Never>
    typealias HTTPCompleted = @Sendable (UInt64, UUID, RustBackendHTTPFixture.Response) -> Void
    typealias Wake = @Sendable (UUID) -> Void

    private struct Lease {
        let connection: UUID
        let account: UUID
        let session: XPCServiceSession
        let port: UInt16
        let scope: GHBridgeScope
        let dashboard: Bool
    }

    private struct Waiter {
        let request: UUID
        let connection: UUID
        let account: UUID
        let reply: Reply
        let dashboard: RustBackendDashboardCodec.Reply?
    }

    private struct Effect {
        let connection: UUID
        let session: XPCServiceSession
        let http: URLSession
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
    private var nextToken: UInt64 = 0
    private var timer: (id: UUID, deadline: UInt64, work: Task<Void, Never>)?
    private var buffer = Data(count: Int(GH_BRIDGE_MAX_BODY))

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

    func install(connection: UUID, account: UUID, session: XPCServiceSession, endpoint: URL, dashboard: Bool) -> Bool {
        guard let port = XPCSessionMaterial.rustFixturePort(endpoint) else { return false }
        let scope = makeScope(account: account, connection: connection)
        let mode = UInt64(dashboard ? GH_BRIDGE_MODE_DASHBOARD : GH_BRIDGE_MODE_USER)
        guard apply(GH_BRIDGE_INSTALL, scope: scope, token: mode, code: UInt32(port)) == GH_BRIDGE_OK else { return false }
        lease = Lease(connection: connection, account: account, session: session, port: port, scope: scope, dashboard: dashboard)
        drain()
        return isAvailable
    }

    func detach(connection: UUID, rejected: Bool = false) {
        guard let lease, lease.connection == connection else { return }
        self.lease = nil
        _ = apply(rejected ? GH_BRIDGE_REJECT : GH_BRIDGE_DETACH, scope: lease.scope)
        drain()
    }

    func retire(account: UUID) {
        if lease?.account == account { lease = nil }
        _ = apply(GH_BRIDGE_RETIRE, scope: makeScope(account: account, connection: nil))
        drain()
    }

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

    private func submit(
        request: UUID, connection: UUID, tag: Int, data: Data = Data(),
        dashboard: RustBackendDashboardCodec.Reply? = nil, reply: Reply
    ) {
        guard let lease, lease.connection == connection, isAvailable, lease.dashboard == (dashboard != nil) else {
            reply.resume(returning: .failed(.unavailable))
            return
        }
        guard !pending.values.contains(where: { $0.request == request && $0.connection == connection }) else {
            reply.resume(returning: .failed(.alreadySubmitted))
            return
        }
        guard effects.count < 8, nextToken < .max else {
            reply.resume(returning: .failed(.capacityExceeded))
            return
        }
        nextToken += 1
        let result = apply(tag, scope: lease.scope, token: nextToken, body: data)
        guard result == GH_BRIDGE_OK else {
            let failure: BackendXPCFailure
            switch Int(result) {
            case GH_BRIDGE_FULL: failure = .capacityExceeded
            case GH_BRIDGE_INVALID where dashboard != nil: failure = .invalidMessage
            default: failure = .unavailable
            }
            reply.resume(returning: .failed(failure))
            return
        }
        pending[nextToken] = Waiter(
            request: request, connection: connection, account: lease.account, reply: reply, dashboard: dashboard
        )
        drain()
    }

    func cancel(request: UUID, connection: UUID) -> Bool {
        guard let lease, lease.connection == connection,
              let token = pending.first(where: { $0.value.request == request && $0.value.connection == connection })?.key
        else { return false }
        _ = apply(GH_BRIDGE_CANCEL, scope: lease.scope, token: token)
        drain()
        return true
    }

    func completed(attempt: UInt64, connection: UUID, response: RustBackendHTTPFixture.Response) {
        if let effect = effects[attempt] {
            guard effect.connection == connection else { return }
            effects[attempt] = nil
            effect.session.finishFixtureTask(effect.registration)
            guard !effect.cancelled else { return }
        }
        guard let lease, lease.connection == connection,
              (try? lease.session.checkCurrent(generation: lease.account)) != nil else { return }
        let status = apply(GH_BRIDGE_HTTP, scope: lease.scope, token: attempt, code: response.code,
                           headers: response.headers, body: response.body)
        if status != GH_BRIDGE_OK, status != GH_BRIDGE_STALE {
            close()
            return
        }
        drain()
    }

    func wake(_ id: UUID) {
        guard timer?.id == id, let lease else { return }
        timer = nil
        guard (try? lease.session.checkCurrent(generation: lease.account)) != nil else { return }
        _ = apply(GH_BRIDGE_WAKE, scope: lease.scope)
        drain()
    }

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

    private func apply(
        _ tag: Int, scope: GHBridgeScope, token: UInt64 = 0, code: UInt32 = 0,
        headers: Data = Data(), body: Data = Data()
    ) -> UInt32 {
        guard let handle else { return UInt32(GH_BRIDGE_FATAL) }
        let status = headers.withUnsafeBytes { headerBytes in
            body.withUnsafeBytes { bodyBytes in
                var command = GHBridgeCommand(
                    scope: scope, token: token, instant_ms: Self.now,
                    unix_ms: UInt64(Date().timeIntervalSince1970 * 1000), tag: UInt32(tag), code: code,
                    headers: GHBridgeBytes(bytes: headerBytes.bindMemory(to: UInt8.self).baseAddress, count: UInt32(headers.count)),
                    body: GHBridgeBytes(bytes: bodyBytes.bindMemory(to: UInt8.self).baseAddress, count: UInt32(body.count))
                )
                return gh_bridge_apply(handle, &command)
            }
        }
        if status == GH_BRIDGE_FATAL { close() }
        return status
    }

    private func drain() {
        guard let handle else { return }
        while true {
            var event = GHBridgeEvent()
            let status = buffer.withUnsafeMutableBytes { bytes in
                gh_bridge_next(handle, &event, bytes.bindMemory(to: UInt8.self).baseAddress, UInt32(bytes.count))
            }
            if status == GH_BRIDGE_EMPTY { break }
            guard status == GH_BRIDGE_OK, Self.equal(event.scope.runtime, runtime) else {
                close()
                return
            }
            switch Int(event.tag) {
            case GH_BRIDGE_START:
                start(event: event, data: buffer.prefix(Int(event.count)))
            case GH_BRIDGE_ABORT:
                if var effect = effects[event.token] {
                    effect.cancelled = true
                    effects[event.token] = effect
                    effect.http.invalidateAndCancel()
                }
            case GH_BRIDGE_TERMINAL:
                if let waiter = pending[event.token] {
                    guard Self.equal(event.scope.lease, Self.identifier(waiter.connection)),
                          Self.equal(event.scope.account, Self.identifier(waiter.account)) else {
                        close()
                        return
                    }
                    pending[event.token] = nil
                    waiter.reply.resume(returning: terminal(event: event, dashboard: waiter.dashboard))
                }
            default:
                close()
                return
            }
        }
        var state = GHBridgeState()
        guard gh_bridge_state(handle, &state) == GH_BRIDGE_OK else {
            close()
            return
        }
        rearm(state.wake_ms)
    }

    private func start(event: GHBridgeEvent, data: Data) {
        guard let lease, Self.equal(lease.scope.lease, event.scope.lease),
              Self.equal(lease.scope.account, event.scope.account) else { return }
        let token = event.token
        let connection = lease.connection
        let delegate = RustBackendHTTPFixture { [onHTTP] response in onHTTP(token, connection, response) }
        let registration = UUID()
        let http = delegate.makeSession()
        do {
            // Reserve a platform slot even for cancellation until its delegate has drained.
            let path = lease.dashboard ? "/graphql" : "/user"
            guard effects.count < 8, event.value == path.utf8.count,
                  data.starts(with: path.utf8),
                  let url = URL(string: "http://127.0.0.1:\(lease.port)\(path)") else {
                throw BackendXPCFailure.unavailable
            }
            let payload = data.dropFirst(Int(event.value))
            var request = URLRequest(url: url)
            switch Int(event.code) {
            case GH_BRIDGE_GRAPHQL_POST where lease.dashboard && !payload.isEmpty:
                request.httpMethod = "POST"
                request.httpBody = Data(payload)
                request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            case GH_BRIDGE_NO_VALIDATOR where !lease.dashboard && payload.isEmpty:
                request.httpMethod = "GET"
            case GH_BRIDGE_ETAG, GH_BRIDGE_MODIFIED:
                guard !lease.dashboard, let validator = String(data: payload, encoding: .utf8) else {
                    throw BackendXPCFailure.invalidMessage
                }
                request.httpMethod = "GET"
                request.setValue(validator, forHTTPHeaderField: event.code == GH_BRIDGE_ETAG ? "If-None-Match" : "If-Modified-Since")
            default:
                throw BackendXPCFailure.invalidMessage
            }
            try lease.session.startFixtureTask(generation: lease.account, id: registration) { material in
                guard material.accessToken == XPCSessionMaterial.rustFixtureToken, material.tokenType == "Bearer" else {
                    throw BackendXPCFailure.denied
                }
                request.setValue("\(material.tokenType) \(material.accessToken)", forHTTPHeaderField: "Authorization")
                return http.dataTask(with: request)
            }
            effects[token] = Effect(connection: connection, session: lease.session, http: http, registration: registration)
        } catch {
            http.invalidateAndCancel()
            onHTTP(token, connection, .init(code: UInt32(GH_BRIDGE_HTTP_FAILURE)))
        }
    }

    private func terminal(event: GHBridgeEvent, dashboard: RustBackendDashboardCodec.Reply?) -> BackendXPCResult {
        switch Int(event.code) {
        case GH_BRIDGE_SUCCESS:
            let data = Data(buffer.prefix(Int(event.count)))
            guard let dashboard else { return .rustFixtureRead(data) }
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

    private func rearm(_ deadline: UInt64) {
        if timer?.deadline == deadline { return }
        timer?.work.cancel()
        timer = nil
        guard deadline > 0 else { return }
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
        timer?.work.cancel()
        timer = nil
        for effect in effects.values { effect.http.invalidateAndCancel() }
        effects.removeAll()
        let waiters = pending.values
        pending.removeAll()
        for waiter in waiters { waiter.reply.resume(returning: .failed(.unavailable)) }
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
