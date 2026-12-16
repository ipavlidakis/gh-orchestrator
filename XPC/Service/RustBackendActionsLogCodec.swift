#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Admits the bounded API request and the separate anonymous storage request.
enum RustBackendActionsLogCodec {
    enum Leg: UInt32 {
        case api = 0, storage = 1

        var limit: Int { self == .api ? 0 : 64 * 1024 }
    }

    static func request(leg: Leg, bytes: Data, route: RustBackendHTTPRoute) -> URLRequest? {
        guard let target = String(data: bytes, encoding: .utf8) else { return nil }
        let url: URL?
        switch route {
        case .gitHub:
            url = switch leg {
            case .api: RustBackendHTTPRoute.gitHubActionsTarget(target, resource: "jobs", suffix: "logs")
            case .storage: URLSessionGitHubHTTPTransport.actionsLogStorageURL(target)
            }
#if !RUST_ONLY_BACKEND
        case .loopback(let port):
            url = loopbackURL(leg: leg, target: target, port: port)
#endif
        }
        guard let url else { return nil }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpMethod = "GET"
        request.httpShouldHandleCookies = false
        switch leg {
        case .api:
            request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
            request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        case .storage:
            request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        }
        return request
    }

#if !RUST_ONLY_BACKEND
    private static func loopbackURL(leg: Leg, target: String, port: UInt16) -> URL? {
        let path: String
        switch leg {
        case .api:
            let prefix = "/repos/fixture/project/actions/jobs/"
            let suffix = "/logs"
            guard target.hasPrefix(prefix), target.hasSuffix(suffix), target.count > prefix.count + suffix.count,
                  let id = Int64(target.dropFirst(prefix.count).dropLast(suffix.count)), id > 0,
                  target == "\(prefix)\(id)\(suffix)" else { return nil }
            path = target
        case .storage:
            let prefix = "https://results-receiver.actions.githubusercontent.com/rust-log/"
            let query = "?sig=fixture%2Bexact%3D"
            let routes = ["plain", "large", "lines", "expired", "invalid", "redirect", "hold"]
            guard let route = routes.first(where: { target == prefix + $0 + query }) else { return nil }
            path = "/rust-log-storage/" + route + query
        }
        return URL(string: "http://127.0.0.1:\(port)\(path)")
    }

#endif
    static func response(_ value: ActionsLogHTTPResponse, leg: Leg) -> RustBackendHTTP.Response {
        var headers = Data([value.isTruncated ? 1 : 0])
        do {
            try append(leg == .api ? value.response.value(forHTTPHeaderField: "Location") : nil, to: &headers)
            try append(leg == .storage ? value.response.mimeType : nil, to: &headers)
        } catch { return .init(code: 0) }
        guard headers.count <= GH_BRIDGE_MAX_HEADERS, value.bytes.count <= leg.limit else { return .init(code: 0) }
        return .init(code: UInt32(value.response.statusCode), headers: headers, body: value.bytes)
    }

    private static func append(_ value: String?, to bytes: inout Data) throws {
        bytes.append(value == nil ? 0 : 1)
        if let value { try RustBackendDashboardCodec.append(value, to: &bytes) }
    }

    static func preview(_ bytes: Data) -> ActionsJobLog? {
        guard let first = bytes.first, bytes.count <= 3 * 64 * 1024 + 1,
              let text = String(data: bytes.dropFirst(), encoding: .utf8) else { return nil }
        let truncation: ActionsJobLog.Truncation?
        switch first {
        case 0: truncation = nil
        case 1: truncation = .beginning
        case 2: truncation = .end
        default: return nil
        }
        return ActionsJobLog(text: text, truncation: truncation)
    }

    static func failure(_ code: UInt64) -> BackendXPCFailure {
        let reason: ActionsCheckError = switch code {
        case 0: .logAccessDenied
        case 1: .logExpired
        case 2: .logRedirectRejected
        case 3: .logUnavailable
        default: .logRequestFailed
        }
        return .actions(.diagnostics(reason))
    }
}
#endif
