import AppKit
import Foundation

private typealias Completion = @convention(c) @Sendable (UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void
private typealias TimeChanged = @convention(c) @Sendable (Bool) -> Void

/// Supplies metadata bytes and native install effects to the Rust updater.
@MainActor
private final class FrontendUpdateHost {
    static let shared = FrontendUpdateHost()
    private static let latestRelease = URL(string: "https://api.github.com/repos/ipavlidakis/gh-orchestrator/releases/latest")!
    private let installer = NativeUpdateInstaller()
    private var prepared: (UInt64, NativeUpdateInstaller.Prepared)?
    private var task: Task<Void, Never>?
    private var wakeObserver: NSObjectProtocol?
    private var clockObserver: NSObjectProtocol?

    func start(timeChanged: @escaping TimeChanged) {
        guard wakeObserver == nil else { return }
        wakeObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: .main
        ) { _ in
            timeChanged(true)
        }
        clockObserver = NotificationCenter.default.addObserver(
            forName: .NSSystemClockDidChange, object: nil, queue: .main
        ) { _ in
            timeChanged(false)
        }
    }

    func stop() {
        if let wakeObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(wakeObserver)
        }
        if let clockObserver {
            NotificationCenter.default.removeObserver(clockObserver)
        }
        wakeObserver = nil
        clockObserver = nil
        task?.cancel()
        task = nil
        if let (_, update) = prepared {
            prepared = nil
            installer.discard(update)
        }
    }

    func request(_ kind: Int32, id: UInt64, input: Data, complete: @escaping Completion) {
        if kind == 4 {
            guard prepared?.0 == id, let (_, update) = prepared else { return }
            prepared = nil
            installer.discard(update)
            return
        }
        guard task == nil else {
            Task { Self.finish(complete, id: id, code: -kind, message: "Another update operation is still in progress.") }
            return
        }
        task = Task {
            let code: Int32
            let output: Data
            do {
                switch kind {
                case 1:
                    output = try await Self.check(input)
                    code = 1
                case 2:
                    let payload = try JSONDecoder().decode(NativeUpdateInstaller.Payload.self, from: input)
                    let target = Bundle.main.bundleURL
                    let installer = installer
                    let preparation = Task.detached {
                        try await installer.prepare(payload, target: target)
                    }
                    let update = try await withTaskCancellationHandler {
                        try await preparation.value
                    } onCancel: {
                        preparation.cancel()
                    }
                    if Task.isCancelled {
                        installer.discard(update)
                        return
                    }
                    prepared = (id, update)
                    output = Data()
                    code = 2
                case 3:
                    guard prepared?.0 == id, let (_, update) = prepared else {
                        throw UpdatePlatformError("The verified update is no longer available. Download it again.")
                    }
                    prepared = nil
                    let installer = installer
                    do {
                        try await Task.detached { try installer.install(update, pid: getpid()) }.value
                    } catch {
                        if !(error is RecoveryRequired) { installer.discard(update) }
                        throw error
                    }
                    task = nil
                    NSApplication.shared.terminate(nil)
                    return
                default:
                    throw UpdatePlatformError("The app received an invalid update operation.")
                }
            } catch {
                code = -kind
                output = Data(error.localizedDescription.utf8)
            }
            guard !Task.isCancelled else { return }
            task = nil
            Self.finish(complete, id: id, code: code, output: output)
        }
    }

    private struct CheckRequest: Decodable {
        let etag: String?
        let lastModified: String?
    }

    private struct Metadata: Encodable {
        let status: Int
        let etag: String?
        let lastModified: String?
        let cacheControl: String?
        let vary: String?
        let remaining: UInt64?
        let resetAt: UInt64?
        let retryAfter: UInt64?
    }

    private static func check(_ input: Data) async throws -> Data {
        let validator = try JSONDecoder().decode(CheckRequest.self, from: input)
        var request = URLRequest(url: latestRelease, cachePolicy: .reloadIgnoringLocalCacheData)
        request.setValue("application/vnd.github+json", forHTTPHeaderField: "Accept")
        request.setValue("2022-11-28", forHTTPHeaderField: "X-GitHub-Api-Version")
        if let etag = validator.etag {
            request.setValue(etag, forHTTPHeaderField: "If-None-Match")
        } else if let lastModified = validator.lastModified {
            request.setValue(lastModified, forHTTPHeaderField: "If-Modified-Since")
        }
        let response = try await AnonymousUpdateTransport.send(request, limit: 4 * 1024 * 1024)
        let header = { (name: String) -> String? in
            guard let value = response.http.value(forHTTPHeaderField: name)?.trimmingCharacters(in: .whitespacesAndNewlines),
                  value.utf8.count <= 4096,
                  !value.unicodeScalars.contains(where: CharacterSet.controlCharacters.contains) else { return nil }
            return value
        }
        let metadata = Metadata(
            status: response.http.statusCode, etag: header("ETag"), lastModified: header("Last-Modified"),
            cacheControl: header("Cache-Control"), vary: header("Vary"),
            remaining: header("X-RateLimit-Remaining").flatMap(UInt64.init),
            resetAt: header("X-RateLimit-Reset").flatMap(UInt64.init),
            retryAfter: header("Retry-After").flatMap(retryDate)
        )
        var payload = try JSONEncoder().encode(metadata)
        payload.append(0x0A)
        payload.append(response.body)
        return payload
    }

    private static func retryDate(_ value: String) -> UInt64? {
        let now = Date().timeIntervalSince1970
        if let delay = UInt64(value) {
            return UInt64(now).addingReportingOverflow(delay).overflow ? UInt64.max : UInt64(now) + delay
        }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        formatter.dateFormat = "EEE, dd MMM yyyy HH:mm:ss zzz"
        guard let date = formatter.date(from: value), date.timeIntervalSince1970 >= 0 else { return nil }
        return UInt64(date.timeIntervalSince1970)
    }

    static func finish(
        _ complete: Completion, id: UInt64, code: Int32, message: String = "", output: Data? = nil
    ) {
        let bytes = output ?? Data(message.utf8)
        bytes.withUnsafeBytes { buffer in
            complete(id, code, buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count)
        }
    }
}

@_cdecl("gh_macos_updater_start")
func ghMacOSUpdaterStart(_ timeChanged: @escaping @convention(c) @Sendable (Bool) -> Void) {
#if !FRONTEND_RENDER_FIXTURE
    MainActor.assumeIsolated { FrontendUpdateHost.shared.start(timeChanged: timeChanged) }
#endif
}

@_cdecl("gh_macos_updater_stop")
func ghMacOSUpdaterStop() {
#if !FRONTEND_RENDER_FIXTURE
    MainActor.assumeIsolated { FrontendUpdateHost.shared.stop() }
#endif
}

@_cdecl("gh_macos_updater_version")
func ghMacOSUpdaterVersion(_ complete: @escaping @convention(c) @Sendable (UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void) {
    MainActor.assumeIsolated {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
        let build = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String ?? "0"
        FrontendUpdateHost.finish(complete, id: 0, code: 0, message: "\(version)\n\(build)")
    }
}

@_cdecl("gh_macos_updater_request")
func ghMacOSUpdaterRequest(
    _ kind: Int32, _ id: UInt64, _ bytes: UnsafePointer<UInt8>?, _ count: Int,
    _ complete: @escaping @convention(c) @Sendable (UInt64, Int32, UnsafePointer<UInt8>?, Int) -> Void
) {
    let valid = (0...32_768).contains(count) && (count == 0 || bytes != nil)
    let input = valid ? bytes.map { Data(bytes: $0, count: count) } ?? Data() : Data()
    MainActor.assumeIsolated { () -> Void in
        guard valid else {
            Task { FrontendUpdateHost.finish(complete, id: id, code: -kind, message: "Invalid update request.") }
            return
        }
#if FRONTEND_RENDER_FIXTURE
        Task { FrontendUpdateHost.finish(complete, id: id, code: -kind, message: "Offline update fixture.") }
#else
        FrontendUpdateHost.shared.request(kind, id: id, input: input, complete: complete)
#endif
    }
}
