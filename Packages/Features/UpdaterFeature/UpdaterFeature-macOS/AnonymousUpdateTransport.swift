import Foundation

/// One bounded request in the app-side anonymous partition.
final class AnonymousUpdateTransport: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    struct Response: Sendable {
        let http: HTTPURLResponse
        let body: Data
    }

    private let limit: Int
    private let destination: FileHandle?
    private let continuation: AsyncThrowingStream<Response, Error>.Continuation
    private let asset: Bool
    // Foundation delivers these callbacks on the session's serial delegate queue.
    private var http: HTTPURLResponse?
    private var count = 0
    private var body = Data()

    private init(
        limit: Int, destination: FileHandle?, continuation: AsyncThrowingStream<Response, Error>.Continuation
    ) {
        self.limit = limit
        self.destination = destination
        self.continuation = continuation
        self.asset = destination != nil
    }

    static func send(_ request: URLRequest, limit: Int, to file: URL? = nil) async throws -> Response {
        let destination = try file.map { try FileHandle(forWritingTo: $0) }
        let (responses, continuation) = AsyncThrowingStream<Response, Error>.makeStream()
        let delegate = AnonymousUpdateTransport(limit: limit, destination: destination, continuation: continuation)
        let configuration = URLSessionConfiguration.ephemeral
        configuration.urlCredentialStorage = nil
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCache = nil
        configuration.requestCachePolicy = .reloadIgnoringLocalCacheData
        configuration.connectionProxyDictionary = [:]
        configuration.timeoutIntervalForRequest = 20
        configuration.timeoutIntervalForResource = destination == nil ? 30 : 15 * 60
        let session = URLSession(configuration: configuration, delegate: delegate, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        var request = request
        request.httpShouldHandleCookies = false
        session.dataTask(with: request).resume()
        return try await withTaskCancellationHandler {
            for try await response in responses {
                try Task.checkCancellation()
                return response
            }
            throw CancellationError()
        } onCancel: {
            session.invalidateAndCancel()
        }
    }

    static func assetURL(_ value: String) -> URL? {
        guard let components = URLComponents(string: value),
              components.host == "github.com", trustedHTTPS(components),
              components.query == nil,
              components.path.hasPrefix("/ipavlidakis/gh-orchestrator/releases/download/"),
              !components.path.split(separator: "/").contains(where: { $0 == "." || $0 == ".." })
        else { return nil }
        return components.url
    }

    private static func trustedHTTPS(_ components: URLComponents) -> Bool {
        components.scheme == "https" && components.user == nil && components.password == nil
            && components.fragment == nil && (components.port == nil || components.port == 443)
    }

    func urlSession(
        _ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        answer(challenge, completionHandler)
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        answer(challenge, completionHandler)
    }

    private func answer(
        _ challenge: URLAuthenticationChallenge,
        _ completion: (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        let serverTrust = challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust
        completion(serverTrust ? .performDefaultHandling : .cancelAuthenticationChallenge, nil)
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void
    ) {
        guard asset, let url = request.url, let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              Self.trustedHTTPS(components),
              ["release-assets.githubusercontent.com", "objects.githubusercontent.com"].contains(components.host ?? "")
        else {
            completionHandler(nil)
            return
        }
        var redirect = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        redirect.httpShouldHandleCookies = false
        completionHandler(redirect)
    }

    func urlSession(
        _ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
        completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void
    ) {
        guard let response = response as? HTTPURLResponse else {
            continuation.finish(throwing: UpdatePlatformError("The update server returned an invalid response."))
            completionHandler(.cancel)
            return
        }
        guard response.expectedContentLength <= limit else {
            continuation.finish(throwing: UpdatePlatformError("The update response exceeds its size limit."))
            completionHandler(.cancel)
            return
        }
        http = response
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        do {
            guard data.count <= limit - count else {
                throw UpdatePlatformError("The update response exceeds its size limit.")
            }
            count += data.count
            if !asset {
                body.append(data)
            } else if http?.statusCode == 200 {
                try destination?.write(contentsOf: data)
            }
        } catch {
            continuation.finish(throwing: error)
            dataTask.cancel()
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        do {
            try destination?.close()
        } catch {
            continuation.finish(throwing: error)
            return
        }
        if let error {
            continuation.finish(throwing: error)
        } else if let http {
            continuation.yield(Response(http: http, body: body))
            continuation.finish()
        } else {
            continuation.finish(throwing: UpdatePlatformError("The update server returned no response."))
        }
    }
}

struct UpdatePlatformError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}
