#if RUST_BACKEND_BRIDGE || RUST_BACKEND_BRIDGE_TESTS
import Foundation

/// Admit only the Settings paths produced by the Rust planners. The origin
/// always comes from the signed lease. Construct the URL from the exact target.
enum RustBackendSettingsHTTP {
    static func url(target: String, post: Bool, port: UInt16) -> URL? {
        guard port != 0, target.utf8.count <= GH_BRIDGE_MAX_SETTINGS_INPUT else { return nil }
        if post {
            guard target == "/graphql" else { return nil }
        } else {
            guard isRestTarget(target) else { return nil }
        }
        let value = "http://127.0.0.1:\(port)\(target)"
        guard let url = URL(string: value), url.absoluteString == value else { return nil }
        return url
    }

    private static func isRestTarget(_ target: String) -> Bool {
        let parts = target.split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false)
        guard let path = parts.first else { return false }
        let query = parts.count == 2 ? parts[1] : nil
        if path == "/user/repos" {
            return query?.wholeMatch(of: #/affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=[1-9][0-9]*/#) != nil
        }
        let components = path.split(separator: "/", omittingEmptySubsequences: false)
        guard components.count >= 4, components[0].isEmpty, components[1] == "repos",
              repositoryComponent(components[2]), repositoryComponent(components[3]) else { return false }
        if components.count == 4 { return query == nil }
        guard components.count >= 6, components[4] == "actions" else { return false }
        if components.count == 6 { return components[5] == "workflows" && query == nil }
        guard components.count == 8, components[6].wholeMatch(of: #/-?[0-9]+/#) != nil else { return false }
        switch (components[5], components[7]) {
        case ("workflows", "runs"):
            return query == nil || query?.wholeMatch(of: #/per_page=100&page=[1-9][0-9]*&created=[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z\.\.[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z/#) != nil
        case ("runs", "jobs"):
            return query == nil || query?.wholeMatch(of: #/(?:per_page=100&)?page=[1-9][0-9]*/#) != nil
        default:
            return false
        }
    }

    private static func repositoryComponent(_ value: Substring) -> Bool {
        value != "." && value != ".." && value.wholeMatch(of: #/[A-Za-z0-9._-]+/#) != nil
    }
}
#endif
