import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

struct ActionsJobLogReader {
    private let byteLimit = 64 * 1024
    private let lineLimit = 400

    func read(
        request: URLRequest,
        transport: any ActionsLogHTTPTransport,
        checkSession: () async throws -> Void
    ) async throws -> ActionsJobLog {
        let redirect = try await response(for: request, limit: 0, transport: transport)
        switch redirect.response.statusCode {
        case 302: break
        case 401, 403: throw ActionsCheckError.logAccessDenied
        case 404, 410: throw ActionsCheckError.logUnavailable
        default: throw ActionsCheckError.logRequestFailed
        }
        guard let location = redirect.response.value(forHTTPHeaderField: "Location"),
              let url = URLSessionGitHubHTTPTransport.actionsLogStorageURL(location) else {
            throw ActionsCheckError.logRedirectRejected
        }

        try await checkSession()
        // Construct a fresh request so GitHub headers never reach the signed URL.
        var download = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        download.httpShouldHandleCookies = false
        download.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        let log = try await response(for: download, limit: byteLimit, transport: transport)
        try await checkSession()
        switch log.response.statusCode {
        case 200: break
        case 401, 403, 410: throw ActionsCheckError.logExpired
        case 404: throw ActionsCheckError.logUnavailable
        case 300..<400: throw ActionsCheckError.logRedirectRejected
        default: throw ActionsCheckError.logRequestFailed
        }

        let mime = log.response.mimeType?.lowercased()
        guard mime == nil || mime == "text/plain" || mime == "application/octet-stream",
              !log.bytes.isEmpty, !log.bytes.contains(0) else { throw ActionsCheckError.logUnavailable }
        let text = String(decoding: log.bytes.prefix(byteLimit), as: UTF8.self)
        if log.isTruncated || log.bytes.count > byteLimit {
            let end = text.indices.lazy.filter { text[$0].isNewline }.dropFirst(lineLimit - 1).first
            return ActionsJobLog(text: end.map { String(text[..<$0]) } ?? text, truncation: .beginning)
        }

        // When the whole body fit, show the lines where the failure usually appears.
        let lines = text.last?.isNewline == true ? text.dropLast() : text[...]
        let cut = lines.indices.reversed().lazy.filter { lines[$0].isNewline }.dropFirst(lineLimit - 1).first
        if let cut {
            return ActionsJobLog(text: String(lines[lines.index(after: cut)...]), truncation: .end)
        }
        return ActionsJobLog(text: text, truncation: nil)
    }

    private func response(
        for request: URLRequest, limit: Int, transport: any ActionsLogHTTPTransport
    ) async throws -> ActionsLogHTTPResponse {
        do {
            try Task.checkCancellation()
            let result = try await transport.actionsLogResponse(for: request, limit: limit)
            try Task.checkCancellation()
            return result
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            // URLSession errors can contain the signed URL. Keep them out of UI and diagnostics.
            try Task.checkCancellation()
            throw ActionsCheckError.logRequestFailed
        }
    }

}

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
