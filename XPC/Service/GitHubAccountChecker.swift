#if RUST_BACKEND_BRIDGE
import Foundation

/// Reads the account of one supplied token on a dedicated signing-gated peer, before any session exists.
actor GitHubAccountChecker {
    private static let maximumBodyBytes = 64 * 1_024

    private let session: XPCServiceSession
    private let route: XPCServiceSession.AccountCheckRoute
    private var active: UUID?
    private var cancelledRequests: Set<UUID> = []
    private var closed = false

    init(session: XPCServiceSession, route: XPCServiceSession.AccountCheckRoute) {
        self.session = session
        self.route = route
    }

    func dispatch(_ request: BackendXPCRequest) async -> BackendXPCResult {
        guard !closed, (try? session.requireAccountCheck(route)) != nil else { return .failed(.disconnected) }
        do {
            switch request.operation {
            case .cancel(let id):
                if active == id {
                    active = nil
                    session.cancelAccountCheckTask(id)
                } else if cancelledRequests.count < 16 {
                    cancelledRequests.insert(id)
                } else {
                    close()
                }
                return .acknowledged
            case .accountCheck(let check):
                guard cancelledRequests.remove(request.id) == nil else { return .failed(.cancelled) }
                return .accountCheck(try await perform(check, id: request.id))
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
        if let active { session.cancelAccountCheckTask(active) }
    }

    private func perform(_ check: BackendXPCAccountCheck, id: UUID) async throws -> BackendXPCAccountCheckResult {
        let url = try userURL(port: check.port)
        guard active == nil, (1...4_096).contains(check.accessToken.utf8.count),
              check.accessToken.utf8.allSatisfy({ (33...126).contains($0) }) else { throw BackendXPCFailure.invalidMessage }
        active = id
        defer { if active == id { active = nil } }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpShouldHandleCookies = false
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        request.setValue("Bearer \(check.accessToken)", forHTTPHeaderField: "Authorization")
        let response = try await fetch(request, id: id)
        try session.requireAccountCheck(route)
        guard !closed, active == id else { throw CancellationError() }
        if response.code == 401 { return .rejected }
        guard response.code == 200 else { throw BackendXPCFailure.unavailable }
        guard let login = try? JSONDecoder().decode(Account.self, from: response.body).login, !login.isEmpty else {
            throw BackendXPCFailure.invalidMessage
        }
        return .account(login: login)
    }

    private struct Account: Decodable { let login: String }

    private func userURL(port: UInt16?) throws -> URL {
        let url: URL?
        switch (route, port) {
        case (.gitHub, nil): url = RustBackendHTTPRoute.gitHubURL(target: "/user")
#if !RUST_ONLY_BACKEND
        case (.loopback, let port?) where port > 0: url = URL(string: "http://127.0.0.1:\(port)/user")
#endif
        default: throw BackendXPCFailure.denied
        }
        guard let url else { throw BackendXPCFailure.invalidMessage }
        return url
    }

    private func fetch(_ request: URLRequest, id: UUID) async throws -> RustBackendHTTP.Response {
        let gate = session
        return try await withCheckedThrowingContinuation { continuation in
            let delegate = RustBackendHTTP(maxBodyBytes: Self.maximumBodyBytes) { response in
                gate.finishRequestTask(id)
                continuation.resume(returning: response)
            }
            let http = delegate.makeSession()
            do {
                try gate.startAccountCheckTask(route: route, id: id) { http.dataTask(with: request) }
            } catch {
                http.invalidateAndCancel()
                continuation.resume(throwing: error)
            }
        }
    }
}
#endif
