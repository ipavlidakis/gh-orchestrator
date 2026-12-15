#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCore

/// One loopback-only pre-auth driver for the negotiated signing-gated peer.
actor RustOAuthFixture {
    private struct Active {
        let id: UUID
        let port: UInt16
        let handle: Handle
        var request: UUID?
    }

    private let session: XPCServiceSession
    private var active: Active?
    private var usedAttempts: Set<UUID> = []
    private var cancelledRequests: Set<UUID> = []
    private var closed = false

    init(session: XPCServiceSession) {
        self.session = session
    }

    func dispatch(_ request: BackendXPCRequest) async -> BackendXPCResult {
        guard !closed, (try? session.checkRustOAuthFixture()) != nil else { return .failed(.disconnected) }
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
        case .begin(let attempt, let port):
            guard port > 0 else { throw BackendXPCFailure.invalidMessage }
            guard usedAttempts.count < 16 else { throw BackendXPCFailure.capacityExceeded }
            guard usedAttempts.insert(attempt).inserted else { throw BackendXPCFailure.alreadySubmitted }
            guard let handle = Handle() else { throw BackendXPCFailure.unavailable }
            retireCurrent()
            active = Active(id: attempt, port: port, handle: handle)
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
        }
    }

    private func drive(_ attempt: UUID, request id: UUID, command: Int) async throws -> BackendXPCResult {
        guard let current = active, current.id == attempt else { throw BackendXPCFailure.cancelled }
        guard current.request == nil else { throw BackendXPCFailure.alreadySubmitted }
        do {
            var event = try current.handle.step(command)
            if event.info.tag == GH_OAUTH_HTTP {
                let request = try httpRequest(event, port: current.port)
                active?.request = id
                let response = try await fetch(request, id: id)
                try session.checkRustOAuthFixture()
                guard !closed, active?.id == attempt, active?.request == id else { throw CancellationError() }
                active?.request = nil
                event = try current.handle.step(GH_OAUTH_COMPLETE, ticket: event.info.ticket, response: response)
            }
            return try result(event, port: current.port)
        } catch {
            if active?.id == attempt { retireCurrent() }
            throw error
        }
    }

    private func result(_ event: Event, port: UInt16) throws -> BackendXPCResult {
        let info = event.info
        let fields = event.fields
        switch Int(info.tag) {
        case GH_OAUTH_PROMPT:
            guard let url = URL(string: fields[1]), url == endpoint(port: port, path: "/activate") else {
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
            return .rustOAuth(.session(GitHubCore.GitHubSession(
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

    private func httpRequest(_ event: Event, port: UInt16) throws -> URLRequest {
        let method = event.fields[0], path = event.fields[1]
        let form = event.fields[2], authorization = event.fields[3]
        switch (method, path) {
        case ("POST", "/login/device/code"), ("POST", "/login/oauth/access_token"):
            guard !form.isEmpty, authorization.isEmpty else { throw BackendXPCFailure.invalidMessage }
        case ("GET", "/user"):
            guard form.isEmpty, authorization.hasPrefix("Bearer ") else { throw BackendXPCFailure.invalidMessage }
        default:
            throw BackendXPCFailure.invalidMessage
        }
        var request = URLRequest(url: endpoint(port: port, path: path))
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

    private func fetch(_ request: URLRequest, id: UUID) async throws -> RustBackendHTTPFixture.Response {
        let gate = session
        return try await withCheckedThrowingContinuation { continuation in
            let delegate = RustBackendHTTPFixture(maxBodyBytes: Int(GH_OAUTH_BUFFER_SIZE)) { response in
                gate.finishFixtureTask(id)
                continuation.resume(returning: response)
            }
            let http = delegate.makeSession()
            do {
                try gate.startRustOAuthFixtureTask(id: id) { http.dataTask(with: request) }
            } catch {
                http.invalidateAndCancel()
                continuation.resume(throwing: error)
            }
        }
    }

    private func retireCurrent() {
        let id = active?.request
        active = nil
        if let id { session.cancelRustOAuthFixtureTask(id) }
    }

    private func endpoint(port: UInt16, path: String) -> URL {
        // Port is a UInt16 and path is one of the checked local fixture paths.
        URL(string: "http://127.0.0.1:\(port)\(path)")!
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

        init?() {
            guard let pointer = gh_oauth_fixture_create(
                UInt32(GH_OAUTH_FIXTURE_VERSION), UInt32(MemoryLayout<GHOAuthEvent>.size)
            ) else { return nil }
            self.pointer = pointer
        }

        deinit { gh_oauth_fixture_destroy(pointer) }

        func step(
            _ command: Int, ticket: UInt64 = 0, response: RustBackendHTTPFixture.Response? = nil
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
                        pointer, UInt32(command), ticket, RustOAuthFixture.now, responseCode,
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
