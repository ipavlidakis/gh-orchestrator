import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// URLSession calls this delegate on its serial delegate queue.
final class ActionsLogResponseReader: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let limit: Int
    private let continuation: AsyncThrowingStream<ActionsLogHTTPResponse, Error>.Continuation
    private var response: HTTPURLResponse?
    private var bytes = Data()

    init(limit: Int, continuation: AsyncThrowingStream<ActionsLogHTTPResponse, Error>.Continuation) {
        self.limit = max(0, limit)
        self.continuation = continuation
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge,
        completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
    ) {
        // Leave TLS verification to URLSession and decline credential challenges.
        #if canImport(FoundationNetworking)
        let isServerTrust = false
        #else
        let isServerTrust = challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust
        #endif
        completionHandler(isServerTrust ? .performDefaultHandling : .cancelAuthenticationChallenge, nil)
    }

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
        guard let http = response as? HTTPURLResponse else {
            continuation.finish(throwing: ActionsCheckError.logUnavailable)
            completionHandler(.cancel)
            return
        }
        let mime = http.mimeType?.lowercased()
        guard limit > 0, http.statusCode == 200,
              mime == nil || mime == "text/plain" || mime == "application/octet-stream" else {
            continuation.yield(ActionsLogHTTPResponse(response: http))
            continuation.finish()
            completionHandler(.cancel)
            return
        }
        self.response = http
        completionHandler(.allow)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard let response else { return }
        let remaining = limit - bytes.count
        bytes.append(data.prefix(remaining))
        if data.count > remaining {
            continuation.yield(ActionsLogHTTPResponse(response: response, bytes: bytes, isTruncated: true))
            continuation.finish()
            self.response = nil
            dataTask.cancel()
        }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: (any Error)?) {
        if let error {
            continuation.finish(throwing: error)
        } else if let response {
            continuation.yield(ActionsLogHTTPResponse(response: response, bytes: bytes))
            continuation.finish()
        } else {
            continuation.finish(throwing: ActionsCheckError.logUnavailable)
        }
    }
}
