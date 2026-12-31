import AppKit

/// One request for a picture of a body. Rust decides which address may be asked
/// and decodes the answer. This reads it without cookies, credential or cache,
/// follows no redirect and stops at the byte limit.
private final class PictureRequest: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let limit: Int
    private let done = DispatchSemaphore(value: 0)
    private var status = 0
    private var bytes = Data()
    private var tooLong = false

    init(limit: Int) { self.limit = limit }

    func run(_ url: URL) -> (status: Int, bytes: Data)? {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.urlCache = nil
        configuration.timeoutIntervalForResource = 15
        configuration.httpAdditionalHeaders = ["User-Agent": "GHOrchestrator"]
        let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        session.dataTask(with: url).resume()
        done.wait()
        return status == 0 || tooLong ? nil : (status, bytes)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard bytes.count + data.count <= limit else {
            tooLong = true
            return dataTask.cancel()
        }
        bytes.append(data)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if error == nil { status = (task.response as? HTTPURLResponse)?.statusCode ?? 0 }
        done.signal()
    }
}

#if FRONTEND_RENDER_FIXTURE
/// The fixture stays offline, so it answers with stripes.
private func fixturePicture() -> Data? {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 480, pixelsHigh: 180, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )
    guard let bitmap else { return nil }
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    for stripe in 0..<8 {
        NSColor(white: stripe.isMultiple(of: 2) ? 0.82 : 0.95, alpha: 1).setFill()
        NSRect(x: 0, y: stripe * 24, width: 480, height: 24).fill()
    }
    return bitmap.representation(using: .png, properties: [:])
}
#endif

/// Blocks, so the caller runs it off the main thread. Returns the HTTP status,
/// or 0 for no answer.
@_cdecl("gh_viewer_fetch_picture")
func ghViewerFetchPicture(
    _ address: UnsafePointer<CChar>, _ limit: Int, _ context: UnsafeMutableRawPointer,
    _ deliver: @convention(c) (UnsafeMutableRawPointer, UnsafePointer<UInt8>, Int) -> Void
) -> UInt16 {
#if FRONTEND_RENDER_FIXTURE
    let answer = fixturePicture().map { (status: 200, bytes: $0) }
#else
    guard let url = URL(string: String(cString: address)), url.scheme == "https" else { return 0 }
    let answer = PictureRequest(limit: limit).run(url)
#endif
    guard let answer else { return 0 }
    answer.bytes.withUnsafeBytes { raw in
        if let base = raw.bindMemory(to: UInt8.self).baseAddress { deliver(context, base, raw.count) }
    }
    return UInt16(clamping: answer.status)
}
