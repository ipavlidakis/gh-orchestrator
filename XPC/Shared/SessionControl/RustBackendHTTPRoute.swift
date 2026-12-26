#if RUST_BACKEND_BRIDGE || RUST_BACKEND_FIXTURE_APP
import Foundation

/// Keeps the Rust request target relative to the selected authenticated origin.
enum RustBackendHTTPRoute {
    case gitHub

#if !RUST_ONLY_BACKEND
    case loopback(UInt16)

    var port: UInt16 {
        switch self {
        case .loopback(let port): port
        case .gitHub: 0
        }
    }

#endif
    var isGitHub: Bool {
        if case .gitHub = self { return true }
        return false
    }

    static func gitHubURL(target: String) -> URL? {
        guard target.hasPrefix("/"), !target.hasPrefix("//"),
              target.utf8.allSatisfy({ (33...126).contains($0) }),
              !target.contains("#"), !target.contains("\\") else { return nil }
        let address = "https://api.github.com" + target
        guard let url = URL(string: address, encodingInvalidCharacters: false), url.absoluteString == address,
              let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              components.scheme == "https", components.host == "api.github.com",
              components.port == nil, components.user == nil, components.password == nil,
              let path = components.percentEncodedPath.removingPercentEncoding,
              !path.contains("\\"), !path.hasPrefix("//"),
              path.split(separator: "/").allSatisfy({ $0 != "." && $0 != ".." }) else { return nil }
        return url
    }

    static func gitHubReadTarget(_ target: String, post: Bool) -> URL? {
        guard post ? target == "/graphql" : target == "/user" || target.hasPrefix("/user/") || target.hasPrefix("/repos/") else {
            return nil
        }
        return gitHubURL(target: target)
    }

    static func gitHubActionsTarget(_ target: String, resource: String, suffix: String? = nil) -> URL? {
        let parts = target.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == (suffix == nil ? 7 : 8), parts[0].isEmpty, parts[1] == "repos",
              parts[2...3].allSatisfy({ part in
                  !part.isEmpty && part.utf8.allSatisfy {
                      (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || [45, 46, 95].contains($0)
                  }
              }), parts[4] == "actions", parts[5] == resource,
              let id = UInt64(parts[6]), id > 0, String(id) == parts[6],
              suffix.map({ parts[7] == $0 }) ?? true, !target.contains("?") else { return nil }
        return gitHubURL(target: target)
    }

    static func gitHubFileCommentTarget(_ target: String) -> URL? {
        let parts = target.split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 7, parts[0].isEmpty, parts[1] == "repos",
              parts[2...3].allSatisfy({ part in
                  !part.isEmpty && part != "." && part != ".." && part.utf8.allSatisfy {
                      (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || [45, 46, 95].contains($0)
                  }
              }), parts[4] == "pulls",
              let number = Int64(parts[5]), number > 0, String(number) == parts[5],
              parts[6] == "comments" else { return nil }
        return gitHubURL(target: target)
    }

    static func request(to url: URL) -> URLRequest {
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        request.httpShouldHandleCookies = false
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        return request
    }

    func authorization(_ material: XPCSessionMaterial) throws -> String {
        guard material.tokenType == "Bearer" else { throw BackendXPCFailure.denied }
        switch self {
        case .gitHub:
            guard material.transport == .rustGitHub else { throw BackendXPCFailure.denied }
#if !RUST_ONLY_BACKEND
        case .loopback(let port):
            guard material.transport == .rustLoopback, material.accessToken == XPCSessionMaterial.rustFixtureToken,
                  material.rustFixtureEndpoint.flatMap(XPCSessionMaterial.rustFixturePort) == port else {
                throw BackendXPCFailure.denied
            }
#endif
        }
        return "Bearer \(material.accessToken)"
    }
}
#endif
