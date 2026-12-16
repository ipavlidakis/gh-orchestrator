import GitHubCoreModels
import GitHubCoreHTTP
import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

actor GitHubReadCoordinator {
    private enum SessionIdentity: Equatable {
        case legacy(GitHubSession)
        case opaque(UUID)
    }

    private let executor: GitHubRequestExecutor
    private let policy: GitHubReadPolicy
    private let sleep: @Sendable (Duration) async throws -> Void
    private var cache: GitHubConditionalReadCache<Key>
    private var sessionIdentity: SessionIdentity?
    private var diagnosticSession = GitHubRequestRecord.Session()
    private var generations: [GitHubReadPolicy.Scope: UInt64] = [:]
    private var flights: [FlightKey: Flight] = [:]
    private var throttles: [ThrottleKey: GitHubRateLimitError] = [:]

    var pendingSubscriberCount: Int {
        flights.values.reduce(0) { $0 + $1.subscribers.count }
    }

    init(
        executor: GitHubRequestExecutor,
        policy: GitHubReadPolicy,
        sleep: @escaping @Sendable (Duration) async throws -> Void
    ) {
        self.executor = executor
        self.policy = policy
        self.sleep = sleep
        cache = GitHubConditionalReadCache(policy: policy)
    }

    func pin(_ source: any GitHubCredentialSource) throws -> Credentials {
        try Task.checkCancellation()
        let current = try source.loadCredentialSnapshot()
        try current?.lease?.checkCurrent()
        let identity = current.map { snapshot in
            snapshot.cacheIdentity.map(SessionIdentity.opaque) ?? .legacy(snapshot.session)
        }
        if identity != sessionIdentity {
            _ = activateSession(identity)
        }
        guard let current else { throw GitHubAPIClientError.missingSession }
        return Credentials(
            session: current.session, scope: scope(for: .authenticated),
            diagnosticSession: diagnosticSession, lease: current.lease
        )
    }

    func replaceSession(
        with session: GitHubSession?,
        persist: @Sendable (GitHubSession?) throws -> Void
    ) throws -> UInt64 {
        try Task.checkCancellation()
        try persist(session)
        return activateSession(session.map(SessionIdentity.legacy))
    }

    func retireSession(cacheIdentity: UUID) -> UInt64? {
        guard sessionIdentity == .opaque(cacheIdentity) else { return nil }
        return activateSession(nil)
    }

    private func activateSession(_ identity: SessionIdentity?) -> UInt64 {
        diagnosticSession.retire()
        diagnosticSession = GitHubRequestRecord.Session()
        sessionIdentity = identity
        throttles = throttles.filter { $0.key.partition != .authenticated }
        return invalidate(.authenticated)
    }

    func invalidate(_ partition: GitHubReadPolicy.Scope) -> UInt64 {
        generations[partition, default: 0] += 1
        invalidateReads { $0.scope.partition == partition }
        return generations[partition, default: 0]
    }

    func invalidateAuthenticatedReads(in expected: Scope? = nil, matching matches: @Sendable (Key) -> Bool) {
        let active = scope(for: .authenticated)
        guard expected == nil || expected == active else { return }
        invalidateReads { $0.scope == active && matches($0) }
    }

    private func invalidateReads(matching matches: (Key) -> Bool) {
        cache.remove(where: matches)
        for key in flights.keys.filter({ matches($0.request) }) {
            guard let flight = flights.removeValue(forKey: key) else { continue }
            flight.task.cancel()
            for subscriber in flight.subscribers.values {
                subscriber.resume(returning: .failure(CancellationError()))
            }
        }
    }

    func data(
        for request: URLRequest,
        operation: String,
        kind: Kind,
        credentials: Credentials? = nil
    ) async throws -> Data {
        let scope = credentials?.scope ?? scope(for: .publicAccess)
        let id = UUID()
        let key = FlightKey(
            request: Key(request: request, operation: operation, kind: kind, scope: scope),
            leaseID: credentials?.lease?.id
        )
        try checkCurrent(scope, lease: credentials?.lease)

        let result = await withTaskCancellationHandler {
            await withCheckedContinuation { continuation in
                subscribe(continuation, id: id, to: key, request: request, lease: credentials?.lease)
            }
        } onCancel: {
            Task { await self.cancel(id, for: key) }
        }
        try checkCurrent(scope, lease: credentials?.lease)
        return try result.get()
    }

    func checkCurrent(_ scope: Scope, lease: GitHubCredentialSnapshot.Lease? = nil) throws {
        try Task.checkCancellation()
        guard scope == self.scope(for: scope.partition) else { throw CancellationError() }
        try lease?.checkCurrent()
    }

    private func scope(for partition: GitHubReadPolicy.Scope) -> Scope {
        Scope(partition: partition, generation: generations[partition, default: 0])
    }

    private func subscribe(
        _ continuation: CheckedContinuation<Result<Data, any Error>, Never>,
        id: UUID,
        to key: FlightKey,
        request: URLRequest,
        lease: GitHubCredentialSnapshot.Lease?
    ) {
        guard (try? checkCurrent(key.request.scope, lease: lease)) != nil else {
            continuation.resume(returning: .failure(CancellationError()))
            return
        }
        if flights[key] != nil {
            flights[key]?.subscribers[id] = continuation
            return
        }
        let flightID = UUID()
        let issuingSession = key.request.scope.partition == .authenticated ? diagnosticSession : nil
        let task = Task {
            let result: Result<Data, any Error>
            do {
                result = .success(try await fetch(request, for: key, id: flightID, issuingSession: issuingSession, lease: lease))
            } catch {
                result = .failure(error)
            }
            finish(key, id: flightID, with: result)
        }
        flights[key] = Flight(id: flightID, task: task, subscribers: [id: continuation])
    }

    private func cancel(_ id: UUID, for key: FlightKey) {
        guard let subscriber = flights[key]?.subscribers.removeValue(forKey: id) else { return }
        if let flight = flights[key], flight.subscribers.isEmpty {
            flights.removeValue(forKey: key)
            flight.task.cancel()
        }
        subscriber.resume(returning: .failure(CancellationError()))
    }

    private func finish(_ key: FlightKey, id: UUID, with result: Result<Data, any Error>) {
        // A transport may return after its last subscriber cancelled and a new flight started.
        guard flights[key]?.id == id, let flight = flights.removeValue(forKey: key) else { return }
        for subscriber in flight.subscribers.values { subscriber.resume(returning: result) }
    }

    private func fetch(
        _ request: URLRequest, for flight: FlightKey, id: UUID, issuingSession: GitHubRequestRecord.Session?,
        lease: GitHubCredentialSnapshot.Lease?
    ) async throws -> Data {
        let key = flight.request
        let primary = ThrottleKey(key: key, kind: key.kind)
        let secondary = ThrottleKey(key: key, kind: nil)
        let startedAt = executor.now()
        try rejectActiveThrottle(primary, secondary, now: startedAt)

        var request = request
        request.cachePolicy = .reloadIgnoringLocalCacheData
        request.httpShouldHandleCookies = false
        let previous = key.kind == .rest ? cache.entry(for: key, now: startedAt) : nil
        previous?.applyValidator(to: &request)
        var didRetry = false

        while true {
            try checkCurrent(key.scope, lease: lease)
            let response = try await executor.send(
                request, operation: key.operation, issuingSession: issuingSession, credentialLease: lease
            )
            try checkCurrent(key.scope, lease: lease)
            guard flights[flight]?.id == id else { throw CancellationError() }
            do {
                return try resolve(response, for: key, previous: previous)
            } catch let GitHubAPIClientError.rateLimited(limit) {
                let bucket = limit.kind == .primary ? primary : secondary
                if limit.retryAt >= (throttles[bucket]?.retryAt ?? .distantPast) {
                    throttles[bucket] = limit
                }
                let now = executor.now()
                let deadline = max(throttles[primary]?.retryAt ?? now, throttles[secondary]?.retryAt ?? now)
                let delay = deadline.timeIntervalSince(now)
                guard !didRetry, let maximum = policy.maximumRetryDelay, delay <= maximum else {
                    throw GitHubAPIClientError.rateLimited(limit)
                }
                didRetry = true
                if delay > 0 { try await sleep(.seconds(delay)) }
                try checkCurrent(key.scope, lease: lease)
                try rejectActiveThrottle(primary, secondary, now: executor.now())
            }
        }
    }

    private func rejectActiveThrottle(_ primary: ThrottleKey, _ secondary: ThrottleKey, now: Date) throws {
        let active = [throttles[primary], throttles[secondary]].compactMap { $0 }.max { $0.retryAt < $1.retryAt }
        if let active, active.retryAt > now { throw GitHubAPIClientError.rateLimited(active) }
    }

    private func resolve(
        _ response: GitHubRequestExecutor.Response,
        for key: Key,
        previous: GitHubConditionalReadCache<Key>.Entry?
    ) throws -> Data {
        let status = response.http.statusCode
        if status == 304, key.kind == .rest {
            guard let previous else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub returned 304 without a cached representation.")
            }
            cache.store(previous.data, response: response.http, for: key, revalidating: previous, now: executor.now())
            return previous.data
        }
        if [401, 403, 404, 410].contains(status) { cache.remove(key) }
        let data = try executor.validatedData(from: response, graphQL: key.kind == .graphQL)
        if status == 200, key.kind == .rest {
            cache.store(data, response: response.http, for: key, revalidating: nil, now: executor.now())
        }
        return data
    }

    enum Kind: Hashable {
        case rest
        case graphQL
    }

    struct Scope: Hashable {
        let partition: GitHubReadPolicy.Scope
        let generation: UInt64
    }

    struct Credentials: Sendable {
        let session: GitHubSession
        let scope: Scope
        let diagnosticSession: GitHubRequestRecord.Session
        let lease: GitHubCredentialSnapshot.Lease?
    }

    private struct FlightKey: Hashable {
        let request: Key
        let leaseID: UUID?
    }

    struct Key: Hashable {
        let url: URL?
        let method: String?
        let headers: [String: String]
        let body: Data?
        let operation: String
        let kind: Kind
        let scope: Scope

        init(request: URLRequest, operation: String, kind: Kind, scope: Scope) {
            url = request.url
            method = request.httpMethod
            headers = (request.allHTTPHeaderFields ?? [:]).reduce(into: [:]) { result, header in
                let name = header.key.lowercased()
                // The authentication generation identifies credentials without putting tokens in keys.
                if name != "authorization" { result[name] = header.value }
            }
            body = request.httpBody
            self.operation = operation
            self.kind = kind
            self.scope = scope
        }
    }

    private struct ThrottleKey: Hashable {
        let scheme: String?
        let host: String?
        let port: Int?
        let partition: GitHubReadPolicy.Scope
        let kind: Kind?

        init(key: Key, kind: Kind?) {
            scheme = key.url?.scheme?.lowercased()
            host = key.url?.host?.lowercased()
            port = key.url?.port
            partition = key.scope.partition
            self.kind = kind
        }
    }

    private struct Flight {
        let id: UUID
        let task: Task<Void, Never>
        var subscribers: [UUID: CheckedContinuation<Result<Data, any Error>, Never>]
    }
}
