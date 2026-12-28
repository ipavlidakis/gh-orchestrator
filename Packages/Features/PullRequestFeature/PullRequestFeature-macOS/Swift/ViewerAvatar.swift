import AppKit

/// Loads public profile images. Requests carry no credentials or cookies and
/// reach only GitHub's avatar hosts.
@MainActor
final class ViewerAvatars: NSObject {
    static let shared = ViewerAvatars()
    private static let byteLimit = 1 << 20
    private let images = NSCache<NSURL, NSImage>()
    private var requests: [URL: Task<NSImage?, Never>] = [:]
    private lazy var session: URLSession = {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.httpCookieStorage = nil
        configuration.httpShouldSetCookies = false
        configuration.urlCredentialStorage = nil
        configuration.timeoutIntervalForRequest = 15
        return URLSession(configuration: configuration, delegate: AvatarRedirects(), delegateQueue: nil)
    }()

    nonisolated static func allows(_ url: URL) -> Bool {
        guard url.scheme == "https", url.user == nil, url.password == nil, url.port == nil else { return false }
        return url.host == "avatars.githubusercontent.com"
            || (url.host == "github.com" && url.pathComponents.count == 2 && url.pathExtension == "png")
    }

    func image(at address: String) async -> NSImage? {
        guard let url = URL(string: address), Self.allows(url) else { return nil }
        if let image = images.object(forKey: url as NSURL) { return image }
        if let request = requests[url] { return await request.value }
#if FRONTEND_RENDER_FIXTURE
        let request = Task<NSImage?, Never> { Self.fixtureImage(address) }
#else
        let session = session
        let request = Task<NSImage?, Never> {
            guard let (data, response) = try? await session.data(from: url),
                  (response as? HTTPURLResponse)?.statusCode == 200, data.count <= Self.byteLimit else { return nil }
            return NSImage(data: data)
        }
#endif
        requests[url] = request
        let image = await request.value
        requests[url] = nil
        if let image { images.setObject(image, forKey: url as NSURL) }
        return image
    }

    /// The image as a small PNG for surfaces that cannot draw an `NSImage`.
    func png(at address: String) async -> Data? {
        guard let image = await image(at: address),
              let bitmap = NSBitmapImageRep(
                  bitmapDataPlanes: nil, pixelsWide: 56, pixelsHigh: 56, bitsPerSample: 8, samplesPerPixel: 4,
                  hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
              ) else { return nil }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
        NSGraphicsContext.current?.imageInterpolation = .high
        image.draw(in: NSRect(x: 0, y: 0, width: 56, height: 56))
        return bitmap.representation(using: .png, properties: [:])
    }

#if FRONTEND_RENDER_FIXTURE
    /// The fixture stays offline, so it draws a stand-in portrait.
    private static func fixtureImage(_ address: String) -> NSImage {
        let hue = CGFloat(address.utf8.reduce(0) { ($0 * 31 + Int($1)) % 360 }) / 360
        return NSImage(size: NSSize(width: 56, height: 56), flipped: false) { rect in
            NSColor(hue: hue, saturation: 0.45, brightness: 0.75, alpha: 1).setFill()
            rect.fill()
            NSColor(white: 1, alpha: 0.9).setFill()
            NSBezierPath(ovalIn: NSRect(x: 18, y: 26, width: 20, height: 20)).fill()
            NSBezierPath(ovalIn: NSRect(x: 8, y: -16, width: 40, height: 38)).fill()
            return true
        }
    }
#endif
}

private final class AvatarRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(request.url.map(ViewerAvatars.allows) == true ? request : nil)
    }
}

/// A round avatar with the author's initial until the image arrives.
@MainActor
final class ViewerAvatarView: ViewerSurface {
    static let diameter: CGFloat = 24
    private let image = NSImageView()
    private var request: Task<Void, Never>?

    init(author: String, address: String?) {
        super.init(fill: ViewerColors.border, radius: Self.diameter / 2)
        setAccessibilityElement(false)
        let initial = NSTextField(labelWithString: String(author.prefix(1)).uppercased())
        initial.font = .systemFont(ofSize: 11, weight: .semibold)
        initial.setAccessibilityElement(false)
        image.imageScaling = .scaleProportionallyUpOrDown
        image.setAccessibilityElement(false)
        for view in [initial, image] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: Self.diameter),
            heightAnchor.constraint(equalToConstant: Self.diameter),
            initial.centerXAnchor.constraint(equalTo: centerXAnchor),
            initial.centerYAnchor.constraint(equalTo: centerYAnchor),
            image.leadingAnchor.constraint(equalTo: leadingAnchor),
            image.trailingAnchor.constraint(equalTo: trailingAnchor),
            image.topAnchor.constraint(equalTo: topAnchor),
            image.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        guard let address else { return }
        request = Task { [weak self] in
            let loaded = await ViewerAvatars.shared.image(at: address)
            guard !Task.isCancelled, let loaded else { return }
            self?.image.image = loaded
        }
    }

    required init?(coder: NSCoder) { nil }

    deinit { request?.cancel() }
}
