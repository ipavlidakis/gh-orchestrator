#if RUST_BACKEND_BRIDGE
import Foundation

/// A single bounded HTTP effect. The Rust coordinator decides whether to send or retry.
final class RustBackendHTTPFixture: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    struct Response: Sendable {
        let code: UInt32
        var headers = Data()
        var body = Data()
    }

    private let completion: @Sendable (Response) -> Void
    private let maxBodyBytes: Int
    // Foundation calls these only on this session's serial delegate queue.
    private var response = Response(code: UInt32(GH_BRIDGE_HTTP_FAILURE))

    init(maxBodyBytes: Int = Int(GH_BRIDGE_MAX_BODY), completion: @escaping @Sendable (Response) -> Void) {
        self.maxBodyBytes = maxBodyBytes
        self.completion = completion
    }

    func makeSession() -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.urlCache = nil
        configuration.urlCredentialStorage = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.connectionProxyDictionary = [:]
        configuration.timeoutIntervalForRequest = 10
        configuration.timeoutIntervalForResource = 12
        return URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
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
        session.finishTasksAndInvalidate()
        completion(result)
    }

    private static func encodeHeaders(_ fields: [AnyHashable: Any]) -> Data? {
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
#endif
