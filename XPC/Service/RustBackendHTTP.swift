#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels
import Synchronization

/// A single bounded HTTP effect. The Rust coordinator decides whether to send or retry.
final class RustBackendHTTP: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    struct Response: Sendable {
        let code: UInt32
        var headers = Data()
        var body = Data()
        var diagnostic: GitHubRequestRecord?
    }

    struct Observation: Sendable {
        private let start = ContinuousClock.now
        private let method: String
        private let endpoint: String
        private let operation: String?

        init(_ request: URLRequest, operation: String? = nil) {
            method = request.httpMethod ?? "GET"
            endpoint = request.url.map { ($0.host ?? "") + $0.path } ?? "Unknown endpoint"
            if let operation {
                self.operation = operation
            } else if let body = request.httpBody, body.count <= Int(GH_BRIDGE_MAX_BODY),
                      let fields = (try? JSONSerialization.jsonObject(with: body)) as? [String: Any],
                      let query = fields["query"] as? String,
                      let match = query.prefix(256).firstMatch(of: /(?:query|mutation)\s+([A-Za-z][A-Za-z0-9_]{0,80})/) {
                self.operation = String(match.1)
            } else {
                self.operation = nil
            }
        }

        func record(_ response: Response) -> GitHubRequestRecord {
            let status = (200...599).contains(response.code) ? Int(response.code) : nil
            let rateLimit = status == nil ? nil : Self.rateLimit(response.headers)
            return GitHubRequestRecord(
                timestamp: Date(), method: method, endpoint: endpoint, statusCode: status,
                rateLimit: rateLimit, errorMessage: error(response, status: status),
                isAuthenticated: true, operation: operation, transportDuration: start.duration(to: .now),
                decodedResponseBytes: status == nil ? nil : response.body.count
            )
        }

        private func error(_ response: Response, status: Int?) -> String? {
            if response.code == GH_BRIDGE_HTTP_OVERFLOW { return "GitHub response exceeded the size limit." }
            guard let status else { return "GitHub transport failed." }
            guard (200...299).contains(status), endpoint.hasSuffix("/graphql") || operation == "PRFileViewed" else {
                return nil
            }
            // The HTTP collector has already bounded the body. Keep only the envelope outcome.
            guard let envelope = (try? JSONSerialization.jsonObject(with: response.body)) as? [String: Any] else {
                return "GitHub returned an invalid GraphQL response."
            }
            switch envelope["errors"] {
            case nil, is NSNull: return nil
            case let errors as [Any]: return errors.isEmpty ? nil : "GitHub GraphQL request failed."
            default: return "GitHub returned an invalid GraphQL response."
            }
        }

        private static func rateLimit(_ headers: Data) -> GitHubRateLimitStatus? {
            let pairs = String(decoding: headers, as: UTF8.self).split(separator: "\n").compactMap { line -> (Substring, Substring)? in
                let pair = line.split(separator: ":", maxSplits: 1)
                guard pair.count == 2, pair[0].hasPrefix("x-ratelimit-") else { return nil }
                return (pair[0], pair[1])
            }
            let fields = Dictionary(pairs, uniquingKeysWith: { first, _ in first })
            guard let limit = fields["x-ratelimit-limit"].flatMap({ Int($0) }), limit >= 0,
                  let remaining = fields["x-ratelimit-remaining"].flatMap({ Int($0) }), remaining >= 0,
                  let used = fields["x-ratelimit-used"].flatMap({ Int($0) }), used >= 0,
                  let reset = fields["x-ratelimit-reset"].flatMap({ Int($0) }), reset >= 0 else { return nil }
            let resource = fields["x-ratelimit-resource"].map(String.init) ?? "unknown"
            return .init(limit: limit, remaining: remaining, used: used,
                         resetDate: Date(timeIntervalSince1970: TimeInterval(reset)), resource: resource)
        }
    }

    private let completion: @Sendable (Response) -> Void
    private let maxBodyBytes: Int
    private let ownsSession: Bool
    // Foundation calls these only on this session's serial delegate queue.
    private var response = Response(code: UInt32(GH_BRIDGE_HTTP_FAILURE))

    init(maxBodyBytes: Int = Int(GH_BRIDGE_MAX_BODY), ownsSession: Bool = true, completion: @escaping @Sendable (Response) -> Void) {
        self.maxBodyBytes = maxBodyBytes
        self.ownsSession = ownsSession
        self.completion = completion
    }

    func makeSession() -> URLSession {
        URLSession(configuration: Self.configuration(), delegate: self, delegateQueue: nil)
    }

    static func configuration() -> URLSessionConfiguration {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.connectionProxyDictionary = [:]
        configuration.timeoutIntervalForRequest = 10
        configuration.timeoutIntervalForResource = 12
        return configuration
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }

    func urlSession(
        _ session: URLSession, dataTask: URLSessionDataTask, didReceive received: URLResponse,
        completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void
    ) {
        guard let received = received as? HTTPURLResponse, (200...599).contains(received.statusCode) else {
            completionHandler(.cancel)
            return
        }
        guard received.expectedContentLength <= maxBodyBytes,
              received.allHeaderFields.count <= 64,
              let headers = Self.encodeHeaders(received.allHeaderFields) else {
            response = Response(code: UInt32(GH_BRIDGE_HTTP_OVERFLOW))
            completionHandler(.cancel)
            return
        }
        response = Response(code: UInt32(received.statusCode), headers: headers)
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard response.code >= 200 else { return }
        guard data.count <= maxBodyBytes - response.body.count else {
            response = Response(code: UInt32(GH_BRIDGE_HTTP_OVERFLOW))
            dataTask.cancel()
            return
        }
        response.body.append(data)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        let result = error == nil || response.code == GH_BRIDGE_HTTP_OVERFLOW
            ? response : Response(code: UInt32(GH_BRIDGE_HTTP_FAILURE))
        response = Response(code: UInt32(GH_BRIDGE_HTTP_FAILURE))
        if ownsSession { session.finishTasksAndInvalidate() }
        completion(result)
    }

    static func encodeHeaders(_ fields: [AnyHashable: Any]) -> Data? {
        var encoded = Data()
        for (key, value) in fields {
            guard let name = (key as? String)?.lowercased(), let value = value as? String,
                  !name.isEmpty, name.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }),
                  value.utf8.allSatisfy({ $0 >= 32 && $0 != 127 }),
                  name.utf8.count + value.utf8.count + 2 <= Int(GH_BRIDGE_MAX_HEADERS) - encoded.count else { return nil }
            encoded.append(contentsOf: name.utf8)
            encoded.append(58)
            encoded.append(contentsOf: value.utf8)
            encoded.append(10)
        }
        return encoded
    }
}

/// Reuses one ephemeral connection pool for the reads belonging to an installed lease.
final class RustBackendReadTransport {
    private let receiver = Receiver()
    private let session: URLSession

    init() {
        session = URLSession(configuration: RustBackendHTTP.configuration(), delegate: receiver, delegateQueue: nil)
    }

    deinit { session.invalidateAndCancel() }

    func task(
        with request: URLRequest, maxBodyBytes: Int, completion: @escaping @Sendable (RustBackendHTTP.Response) -> Void
    ) -> URLSessionDataTask {
        let task = session.dataTask(with: request)
        receiver.collectors.withLock {
            $0[task.taskIdentifier] = RustBackendHTTP(maxBodyBytes: maxBodyBytes, ownsSession: false, completion: completion)
        }
        return task
    }

    private final class Receiver: NSObject, URLSessionDataDelegate, Sendable {
        let collectors = Mutex<[Int: RustBackendHTTP]>([:])

        func urlSession(
            _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
            newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
        ) {
            completionHandler(nil)
        }

        func urlSession(
            _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
            completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void
        ) {
            let collector = collectors.withLock { $0[dataTask.taskIdentifier] }
            guard let collector else { completionHandler(.cancel); return }
            collector.urlSession(session, dataTask: dataTask, didReceive: response, completionHandler: completionHandler)
        }

        func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
            let collector = collectors.withLock { $0[dataTask.taskIdentifier] }
            collector?.urlSession(session, dataTask: dataTask, didReceive: data)
        }

        func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
            let collector = collectors.withLock { $0.removeValue(forKey: task.taskIdentifier) }
            collector?.urlSession(session, task: task, didCompleteWithError: error)
        }
    }
}
#endif
