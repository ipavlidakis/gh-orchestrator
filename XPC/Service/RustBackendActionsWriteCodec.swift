#if RUST_BACKEND_BRIDGE
import Foundation

/// Private fixture payloads for existing v2 dashboard and Actions writes.
enum RustBackendActionsWriteCodec {
    enum Reply: Equatable {
        case dashboardWrite
        case actionsWrite
        case dashboardConfirmation
        case actionsConfirmation
    }

    struct Command {
        let code: UInt32
        let bytes: Data
        let command: UUID
        let reply: Reply
    }

    static func encode(_ operation: BackendXPCOperation, generation: BackendXPCGeneration) throws -> Command {
        switch operation {
        case .write(.dashboard(.rerunJob(let reference, let run, let job, let command)), _):
            try dashboard(reference, run: run, job: job, command: command, reply: .dashboardWrite, generation: generation)
        case .read(.dashboard(.confirmRetry(let reference, let run, let job, let command)), _):
            try dashboard(reference, run: run, job: job, command: command, reply: .dashboardConfirmation, generation: generation)
        case .write(.actionsFeature(.rerunFailedJobs(let selection, let command)), _):
            try actions(selection, command: command, reply: .actionsWrite, generation: generation)
        case .read(.actionsFeature(.confirmRetry(let selection, let command)), _):
            try actions(selection, command: command, reply: .actionsConfirmation, generation: generation)
        default:
            throw BackendXPCFailure.invalidMessage
        }
    }

    private static func dashboard(
        _ reference: BackendXPCReference, run: Int, job: Int, command: UUID, reply: Reply,
        generation: BackendXPCGeneration
    ) throws -> Command {
        let encoded = try RustBackendDashboardCodec.encode(.resolve(reference), generation: generation).bytes
        let generationBytes = 24
        guard encoded.count > generationBytes else { throw BackendXPCFailure.invalidMessage }
        var bytes = Data(encoded.prefix(generationBytes))
        RustBackendDashboardCodec.append(command, to: &bytes)
        bytes.append(contentsOf: encoded.dropFirst(generationBytes))
        append(run, to: &bytes)
        append(job, to: &bytes)
        guard bytes.count <= GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        return .init(code: reply == .dashboardWrite ? 0 : 2, bytes: bytes, command: command, reply: reply)
    }

    private static func actions(
        _ selection: BackendXPCActionsSelection, command: UUID, reply: Reply, generation: BackendXPCGeneration
    ) throws -> Command {
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(command, to: &bytes)
        RustBackendDashboardCodec.append(selection.id, to: &bytes)
        try RustBackendDashboardCodec.append(selection.address.owner, to: &bytes)
        try RustBackendDashboardCodec.append(selection.address.repository, to: &bytes)
        append(selection.address.number, to: &bytes)
        guard bytes.count <= GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        return .init(code: reply == .actionsWrite ? 1 : 3, bytes: bytes, command: command, reply: reply)
    }

    static func selection(token: UInt64, runtime: GHBridgeID, address: BackendXPCAddress) -> BackendXPCActionsSelection? {
        guard token > 0 else { return nil }
        let high = runtime.high ^ 0x6768_5f61_6374_696f
        let low = runtime.low ^ token
        let value = String(format: "%08llx-%04llx-%04llx-%04llx-%012llx",
                           high >> 32, (high >> 16) & 0xffff, high & 0xffff, low >> 48, low & 0x0000_ffff_ffff_ffff)
        guard let id = UUID(uuidString: value) else { return nil }
        return .init(id: id, address: address)
    }

    static func result(
        value: UInt64, bytes: Data, reply: Reply, command: UUID, generation: BackendXPCGeneration
    ) -> BackendXPCResult {
        switch (value, reply) {
        case (0, .dashboardWrite) where bytes.isEmpty:
            return .written(.dashboard(.rerunAccepted), generation: generation)
        case (0, .actionsWrite) where bytes.isEmpty:
            return .written(.actionsFeature(.rerunAccepted), generation: generation)
        case (1...2, .dashboardConfirmation) where bytes.isEmpty:
            return .read(.dashboard(.retryConfirmed(value == 2)), generation: generation)
        case (1...2, .actionsConfirmation) where bytes.isEmpty:
            return .read(.actionsFeature(.retryConfirmed(value == 2)), generation: generation)
        case (256...274, _):
            return .failed(failure(value - 256, bytes: bytes, command: command, reply: reply))
        default: return .failed(.invalidMessage)
        }
    }

    private static func failure(_ reason: UInt64, bytes: Data, command: UUID, reply: Reply) -> BackendXPCFailure {
        if reason == 14 || reason == 17 {
            var input = RustBackendSettingsCodec.Input(bytes)
            guard let status = try? input.integer(UInt16.self), (300...599).contains(status),
                  input.remaining == 0 else { return .invalidMessage }
            if reply == .dashboardWrite || reply == .dashboardConfirmation {
                return .dashboard(reason == 14 ? .jobRetryStatus(Int(status)) : .requestStatus(Int(status)))
            }
            return .actions(.requestStatus(Int(status)))
        }
        guard bytes.isEmpty else { return .invalidMessage }
        return switch reason {
        case 2: .alreadySubmitted
        case 3: .capacityExceeded
        case 4: .actions(.diagnostics(.retryInProgress))
        case 5: .expiredReference
        case 6: .dashboard(.detail(.changedSession))
        case 7: .cancelled
        case 8: .actions(.diagnostics(.unsupportedCheck))
        case 9: .dashboard(.detail(.changedHead))
        case 10: .actions(.diagnostics(.runChanged))
        case 11: .actions(.diagnostics(.retryLimitReached))
        case 12: .actions(.diagnostics(.retryNotPermitted))
        case 13: .signedOut
        case 15: .uncertain(command: command)
        case 16: .staleReference
        case 18: .actions(.unavailable)
        default: .invalidMessage
        }
    }

    enum Direct: UInt32 {
        case access = 0, current = 1, confirmation = 2, mutation = 3

        func request(target: String, payload: Data, route: RustBackendHTTPRoute) -> URLRequest? {
            if route.isGitHub {
                let url: URL?
                switch self {
                case .access:
                    url = !payload.isEmpty && target == "/graphql" ? RustBackendHTTPRoute.gitHubURL(target: target) : nil
                case .current, .confirmation:
                    url = payload.isEmpty ? RustBackendHTTPRoute.gitHubActionsTarget(target, resource: "runs") : nil
                case .mutation:
                    guard payload.isEmpty else { return nil }
                    url = RustBackendHTTPRoute.gitHubActionsTarget(target, resource: "jobs", suffix: "rerun")
                        ?? RustBackendHTTPRoute.gitHubActionsTarget(target, resource: "runs", suffix: "rerun-failed-jobs")
                }
                guard let url else { return nil }
                return configure(RustBackendHTTPRoute.request(to: url), payload: payload)
            }
#if RUST_ONLY_BACKEND
            return nil
#else
            let prefix = "/repos/fixture/project/actions/"
            switch self {
            case .access:
                guard target == "/graphql", !payload.isEmpty else { return nil }
            case .current, .confirmation:
                guard target == prefix + "runs/99", payload.isEmpty else { return nil }
            case .mutation:
                guard [prefix + "jobs/50/rerun", prefix + "runs/99/rerun-failed-jobs"].contains(target),
                      payload.isEmpty else { return nil }
            }
            guard let url = URL(string: "http://127.0.0.1:\(route.port)\(target)") else { return nil }
            var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
            let accept = self == .mutation && target.hasSuffix("/jobs/50/rerun")
                ? "application/vnd.github+json" : "application/json"
            request.setValue(accept, forHTTPHeaderField: "Accept")
            return configure(request, payload: payload)
#endif
        }

        private func configure(_ base: URLRequest, payload: Data) -> URLRequest {
            var request = base
            request.httpMethod = self == .current || self == .confirmation ? "GET" : "POST"
            if self == .access {
                request.httpBody = payload
                request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            }
            return request
        }

        /// Mark the POST after constructing its task and immediately before the
        /// session registers and resumes it under its physical lease lock.
        /// The mark callback applies the bridge command without draining events
        /// or closing the session. Handle a bridge failure after the lock exits.
        func start(
            _ request: URLRequest, http: URLSession, session: XPCServiceSession,
            account: UUID, registration: UUID, route: RustBackendHTTPRoute, markStarted: () throws -> Void
        ) throws {
            try session.startRequestTask(generation: account, id: registration) { material in
                var outgoing = request
                outgoing.setValue(try route.authorization(material), forHTTPHeaderField: "Authorization")
                let task = http.dataTask(with: outgoing)
                if self == .mutation {
                    do { try markStarted() }
                    catch {
                        task.cancel()
                        throw error
                    }
                }
                return task
            }
        }
    }

#if !RUST_ONLY_BACKEND
    static func coordinatedURL(target: String, port: UInt16) -> URL? {
        let prefix = "/repos/fixture/project/actions/runs/99/attempts/"
        guard target.hasPrefix(prefix) else { return nil }
        let route = target.dropFirst(prefix.count).split(separator: "/", omittingEmptySubsequences: false)
        guard route.count == 2, let attempt = Int(route[0]), (1...50).contains(attempt),
              String(attempt) == route[0], ["jobs", "jobs?page=2", "jobs?page=3", "jobs?page=4"].contains(String(route[1]))
        else { return nil }
        return URL(string: "http://127.0.0.1:\(port)\(target)")
    }

#endif

    private static func append(_ value: Int, to bytes: inout Data) {
        withUnsafeBytes(of: Int64(value).bigEndian) { bytes.append(contentsOf: $0) }
    }
}
#endif
