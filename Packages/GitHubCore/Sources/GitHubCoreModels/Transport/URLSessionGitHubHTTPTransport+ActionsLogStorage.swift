import Foundation

extension URLSessionGitHubHTTPTransport {
    /// Validates a signed GitHub Actions storage destination without following the redirect.
    /// Send only an anonymous request to the returned URL.
    public static func actionsLogStorageURL(_ location: String) -> URL? {
        guard let components = URLComponents(string: location),
              components.scheme?.lowercased() == "https",
              components.user == nil, components.password == nil, components.fragment == nil,
              components.port == nil || components.port == 443,
              let host = components.host?.lowercased(), !components.path.isEmpty,
              let query = components.percentEncodedQuery, !query.isEmpty else { return nil }

        if host == "results-receiver.actions.githubusercontent.com" { return components.url }
        let parts = host.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 5, parts.dropFirst().elementsEqual(["blob", "core", "windows", "net"]),
              let account = parts.first, account.hasPrefix("productionresultssa") else { return nil }
        let shard = account.dropFirst("productionresultssa".count)
        // GitHub publishes these Actions storage shards in its meta endpoint.
        guard let number = Int(shard), shard == String(number),
              (0..<20).contains(number) || (30..<50).contains(number) || (100..<200).contains(number) else { return nil }
        return components.url
    }
}
