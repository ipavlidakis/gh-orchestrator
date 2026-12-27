#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Drives one pre-auth attempt on a dedicated signing-gated peer.
actor RustOAuthTransport {
    private enum Endpoint {
#if !RUST_ONLY_BACKEND
        case loopback(UInt16)
#endif
        case gitHub

        func url(path: String) -> URL? {
            switch self {
#if !RUST_ONLY_BACKEND
            case .loopback(let port): return URL(string: "http://127.0.0.1:\(port)\(path)")
#endif
            case .gitHub:
                switch path {
                case "/user": return RustBackendHTTPRoute.gitHubURL(target: path)
                case "/login/device/code", "/login/oauth/access_token", "/login/device":
                    return URL(string: "https://github.com" + path)
                default: return nil
                }
            }
        }

        var activationURL: URL? {
            switch self {
#if !RUST_ONLY_BACKEND
            case .loopback: url(path: "/activate")
#endif
            case .gitHub: url(path: "/login/device")
            }
        }
    }

    private struct Active {
        let id: UUID
        let endpoint: Endpoint
        let handle: Handle
        var request: UUID?
    }

    private let session: XPCServiceSession
    private let route: XPCServiceSession.OAuthRoute
    private var active: Active?
    private var usedAttempts: Set<UUID> = []
    private var cancelledRequests: Set<UUID> = []
    private var closed = false

#if !RUST_ONLY_BACKEND
    init(session: XPCServiceSession) {
        self.init(session: session, route: .loopback)
    }
#endif

    init(session: XPCServiceSession, route: XPCServiceSession.OAuthRoute) {
        self.session = session
        self.route = route
    }

    func dispatch(_ request: BackendXPCRequest) async -> BackendXPCResult {
        guard !closed, (try? session.checkRustOAuth(route)) != nil else { return .failed(.disconnected) }
        do {
            switch request.operation {
            case .cancel(let id):
                if active?.request == id {
                    retireCurrent()
                } else if cancelledRequests.count < 16 {
                    cancelledRequests.insert(id)
                } else {
                    close()
                }
                return .acknowledged
            case .rustOAuth(let operation):
                guard cancelledRequests.remove(request.id) == nil else { return .failed(.cancelled) }
                return try await perform(operation, request: request.id)
            default:
                return .failed(.unavailable)
            }
        } catch is CancellationError {
            return .failed(.cancelled)
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch {
            return .failed(.unavailable)
        }
    }

    func close() {
        closed = true
        retireCurrent()
    }

    private func perform(_ operation: BackendXPCRustOAuthOperation, request: UUID) async throws -> BackendXPCResult {
        switch operation {
#if RUST_ONLY_BACKEND
        case .begin:
            throw BackendXPCFailure.unavailable
#else
        case .begin(let attempt, let port):
            guard route == .loopback, port > 0 else { throw BackendXPCFailure.invalidMessage }
            try begin(attempt, endpoint: .loopback(port), handle: Handle())
            return try await drive(attempt, request: request, command: GH_OAUTH_ADVANCE)
#endif
        case .beginGitHub(let attempt, let clientID, let scopes):
            guard route == .gitHub else { throw BackendXPCFailure.denied }
            try begin(attempt, endpoint: .gitHub, handle: Handle(clientID: clientID, scopes: scopes))
            return try await drive(attempt, request: request, command: GH_OAUTH_ADVANCE)
        case .advance(let attempt):
            return try await drive(attempt, request: request, command: GH_OAUTH_ADVANCE)
        case .takeSession(let attempt):
            return try await drive(attempt, request: request, command: GH_OAUTH_TAKE_SESSION)
        case .retire(let attempt):
            // A retire arriving ahead of its begin also fences the attempt.
            if active?.id == attempt {
                retireCurrent()
            } else if usedAttempts.count < 16 {
                usedAttempts.insert(attempt)
            }
            return .acknowledged
        case .verifyAccount(let accessToken, let port):
            return try await verifyAccount(accessToken, port: port, request: request)
        }
    }

    /// Reads the login with this exact token. The device flow does the same after it issues one.
    private func verifyAccount(_ accessToken: String, port: UInt16?, request id: UUID) async throws -> BackendXPCResult {
        let endpoint: Endpoint
        switch (route, port) {
        case (.gitHub, nil): endpoint = .gitHub
#if !RUST_ONLY_BACKEND
        case (.loopback, let port?) where port > 0: endpoint = .loopback(port)
#endif
        default: throw BackendXPCFailure.denied
        }
        guard active == nil, (1...4_096).contains(accessToken.utf8.count),
              accessToken.utf8.allSatisfy({ (33...126).contains($0) }) else { throw BackendXPCFailure.invalidMessage }
        let response = try await fetch(httpRequest("GET", "/user", authorization: "Bearer \(accessToken)", endpoint: endpoint), id: id)
        try session.checkRustOAuth(route)
        if response.code == 401 { return .rustOAuth(.rejected) }
        guard response.code == 200 else { throw BackendXPCFailure.unavailable }
        guard let login = try? JSONDecoder().decode(Account.self, from: response.body).login, !login.isEmpty else {
            throw BackendXPCFailure.invalidMessage
        }
        return .rustOAuth(.account(login: login))
    }

    private struct Account: Decodable { let login: String }

    private func begin(_ attempt: UUID, endpoint: Endpoint, handle: @autoclosure () -> Handle?) throws {
        guard usedAttempts.count < 16 else { throw BackendXPCFailure.capacityExceeded }
        guard usedAttempts.insert(attempt).inserted else { throw BackendXPCFailure.alreadySubmitted }
        guard let handle = handle() else { throw BackendXPCFailure.invalidMessage }
        retireCurrent()
        active = Active(id: attempt, endpoint: endpoint, handle: handle)
    }

    private func drive(_ attempt: UUID, request id: UUID, command: Int) async throws -> BackendXPCResult {
        guard let current = active, current.id == attempt else { throw BackendXPCFailure.cancelled }
        guard current.request == nil else { throw BackendXPCFailure.alreadySubmitted }
        do {
            var event = try current.handle.step(command)
            if event.info.tag == GH_OAUTH_HTTP {
                let request = try httpRequest(event, endpoint: current.endpoint)
                active?.request = id
                let response = try await fetch(request, id: id)
                try session.checkRustOAuth(route)
                guard !closed, active?.id == attempt, active?.request == id else { throw CancellationError() }
                active?.request = nil
                event = try current.handle.step(GH_OAUTH_COMPLETE, ticket: event.info.ticket, response: response)
            }
            return try result(event, endpoint: current.endpoint)
        } catch {
            if active?.id == attempt { retireCurrent() }
            throw error
        }
    }

    private func result(_ event: Event, endpoint: Endpoint) throws -> BackendXPCResult {
        let info = event.info
        let fields = event.fields
        switch Int(info.tag) {
        case GH_OAUTH_PROMPT:
            guard let url = URL(string: fields[1]), url == endpoint.activationURL else {
                throw BackendXPCFailure.invalidMessage
            }
            return .rustOAuth(.prompt(code: fields[0], verificationURL: url))
        case GH_OAUTH_WAIT:
            let now = Self.now
            let delay = info.milliseconds > now ? info.milliseconds - now : 0
            return .rustOAuth(.wait(milliseconds: delay))
        case GH_OAUTH_PROGRESS:
            return .rustOAuth(.progress)
        case GH_OAUTH_READY:
            return .rustOAuth(.ready)
        case GH_OAUTH_SESSION:
            retireCurrent()
            let now = Self.now
            let wallTime = Date()
            return .rustOAuth(.session(GitHubCoreModels.GitHubSession(
                accessToken: fields[0], tokenType: fields[1], scopes: fields[2].split(separator: " ").map(String.init),
                refreshToken: fields[4].isEmpty ? nil : fields[4],
                accessTokenExpirationDate: expiration(info.milliseconds, now: now, wallTime: wallTime),
                refreshTokenExpirationDate: expiration(info.refresh_expiry, now: now, wallTime: wallTime),
                username: fields[3]
            )))
        case GH_OAUTH_FAILURE:
            retireCurrent()
            switch Int(info.code) {
            case GH_OAUTH_EXPIRED: return .rustOAuth(.expired)
            case GH_OAUTH_ACCESS_DENIED: return .rustOAuth(.accessDenied)
            case GH_OAUTH_REJECTED: return .rustOAuth(.rejected)
            case GH_OAUTH_INVALID_RESPONSE: throw BackendXPCFailure.invalidMessage
            default: throw BackendXPCFailure.unavailable
            }
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    private func httpRequest(_ event: Event, endpoint: Endpoint) throws -> URLRequest {
        try httpRequest(
            event.fields[0], event.fields[1], form: event.fields[2], authorization: event.fields[3], endpoint: endpoint
        )
    }

    private func httpRequest(
        _ method: String, _ path: String, form: String = "", authorization: String, endpoint: Endpoint
    ) throws -> URLRequest {
        switch (method, path) {
        case ("POST", "/login/device/code"), ("POST", "/login/oauth/access_token"):
            guard !form.isEmpty, authorization.isEmpty else { throw BackendXPCFailure.invalidMessage }
        case ("GET", "/user"):
            guard form.isEmpty, authorization.hasPrefix("Bearer ") else { throw BackendXPCFailure.invalidMessage }
        default:
            throw BackendXPCFailure.invalidMessage
        }
        guard let url = endpoint.url(path: path) else { throw BackendXPCFailure.invalidMessage }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpShouldHandleCookies = false
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        if !form.isEmpty {
            request.setValue("application/x-www-form-urlencoded; charset=utf-8", forHTTPHeaderField: "Content-Type")
            request.httpBody = Data(form.utf8)
        }
        if !authorization.isEmpty {
            request.setValue(authorization, forHTTPHeaderField: "Authorization")
        }
        return request
    }

    private func fetch(_ request: URLRequest, id: UUID) async throws -> RustBackendHTTP.Response {
        let gate = session
        return try await withCheckedThrowingContinuation { continuation in
            let delegate = RustBackendHTTP(maxBodyBytes: Int(GH_OAUTH_BUFFER_SIZE)) { response in
                gate.finishRequestTask(id)
                continuation.resume(returning: response)
            }
            let http = delegate.makeSession()
            do {
                try gate.startRustOAuthTask(route: route, id: id) { http.dataTask(with: request) }
            } catch {
                http.invalidateAndCancel()
                continuation.resume(throwing: error)
            }
        }
    }

    private func retireCurrent() {
        let id = active?.request
        active = nil
        if let id { session.cancelRustOAuthTask(id) }
    }

    private func expiration(_ deadline: UInt64, now: UInt64, wallTime: Date) -> Date? {
        guard deadline != .max else { return nil }
        return wallTime.addingTimeInterval((Double(deadline) - Double(now)) / 1_000)
    }

    private static var now: UInt64 { DispatchTime.now().uptimeNanoseconds / 1_000_000 }

    private struct Event {
        let info: GHOAuthEvent
        let fields: [String]
    }

    private final class Handle {
        private let pointer: OpaquePointer

#if !RUST_ONLY_BACKEND
        init?() {
            guard let pointer = gh_oauth_fixture_create(
                UInt32(GH_OAUTH_FIXTURE_VERSION), UInt32(MemoryLayout<GHOAuthEvent>.size)
            ) else { return nil }
            self.pointer = pointer
        }

#endif
        init?(clientID: String, scopes: [String]) {
            guard clientID.utf8.count <= 256, scopes.count <= 32,
                  scopes.allSatisfy({ !$0.isEmpty && $0.utf8.allSatisfy { $0 > 32 && $0 < 127 } }) else { return nil }
            let scope = scopes.joined(separator: " ")
            guard scope.utf8.count <= 2_047 else { return nil }
            let pointer = Array(clientID.utf8).withUnsafeBufferPointer { client in
                Array(scope.utf8).withUnsafeBufferPointer { scopes in
                    gh_oauth_create_configured(
                        UInt32(GH_OAUTH_FIXTURE_VERSION), UInt32(MemoryLayout<GHOAuthEvent>.size),
                        GHBridgeBytes(bytes: client.baseAddress, count: UInt32(client.count)),
                        GHBridgeBytes(bytes: scopes.baseAddress, count: UInt32(scopes.count))
                    )
                }
            }
            guard let pointer else { return nil }
            self.pointer = pointer
        }

        deinit { gh_oauth_fixture_destroy(pointer) }

        func step(
            _ command: Int, ticket: UInt64 = 0, response: RustBackendHTTP.Response? = nil
        ) throws -> Event {
            let responseCode = response?.code ?? UInt32(GH_BRIDGE_HTTP_FAILURE)
            if responseCode == GH_BRIDGE_HTTP_OVERFLOW { throw BackendXPCFailure.responseTooLarge }
            let body = response?.body ?? Data()
            var bytes = Data(count: Int(GH_OAUTH_BUFFER_SIZE))
            var event = GHOAuthEvent()
            let capacity = UInt32(bytes.count)
            let status = body.withUnsafeBytes { source in
                bytes.withUnsafeMutableBytes { destination in
                    gh_oauth_fixture_step(
                        pointer, UInt32(command), ticket, RustOAuthTransport.now, responseCode,
                        GHBridgeBytes(bytes: source.bindMemory(to: UInt8.self).baseAddress, count: UInt32(body.count)),
                        &event, destination.bindMemory(to: UInt8.self).baseAddress, capacity
                    )
                }
            }
            guard status == GH_BRIDGE_OK else { throw BackendXPCFailure.unavailable }
            let lengths = [event.first, event.second, event.third, event.fourth, event.fifth].map(Int.init)
            guard lengths.reduce(0, +) <= bytes.count else { throw BackendXPCFailure.invalidMessage }
            var offset = 0
            let fields = try lengths.map { length in
                let end = offset + length
                defer { offset = end }
                guard let value = String(bytes: bytes[offset..<end], encoding: .utf8) else {
                    throw BackendXPCFailure.invalidMessage
                }
                return value
            }
            return Event(info: event, fields: fields)
        }
    }
}
#endif
