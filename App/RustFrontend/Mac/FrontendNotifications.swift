import AppKit
import GHOrchestratorCore

/// Owns the system notification delegate for the process lifetime, including clicks received at launch.
@MainActor
final class FrontendNotifications: NSObject {
    typealias Callback = @convention(c) (Int32, UnsafePointer<CChar>) -> Void

    static var current: FrontendNotifications?

    private let connection: XPCBackendConnection?
    private let delivery: any LocalNotificationDelivering
    private var callback: Callback?
    private var launchURLs: [URL] = []
    private var updates: Task<Void, Never>?
    private var activeScope: UUID?
    private var permissionTask: Task<Void, Never>?
    private var requestingPermission = false

    init(connection: XPCBackendConnection?, delivery: (any LocalNotificationDelivering)? = nil) {
        self.connection = connection
        self.delivery = delivery ?? UserNotificationCenterDelivery(
            responseRouter: NotificationResponseRouter { url in
                FrontendNotifications.current?.clicked(url)
            }
        )
        super.init()

        NotificationCenter.default.addObserver(
            self, selector: #selector(didBecomeActive), name: NSApplication.didBecomeActiveNotification, object: nil
        )
    }

    func listen(_ callback: @escaping Callback) {
        self.callback = callback
        let pending = launchURLs
        launchURLs.removeAll()
        for url in pending { send(1, url.absoluteString) }
        refreshPermission()
    }

    func activate(_ scope: UUID?) {
        guard scope != activeScope else { return }
        activeScope = scope
        updates?.cancel()
        updates = nil
        guard let scope, let connection else { return }
        updates = Task { [weak self] in
            let feed = await connection.makeSubscription(for: .notifications)
            while !Task.isCancelled {
                do {
                    if case .changed(let occurrences) = try await feed.synchronize(wait: true),
                       !occurrences.isEmpty, let cursor = await feed.checkpoint {
                        await self?.receive(occurrences, cursor: cursor, scope: scope, connection: connection)
                    }
                } catch BackendXPCFailure.incompatibleVersion {
                    break
                } catch {
                    do { try await Task.sleep(for: .seconds(1)) }
                    catch { break }
                }
            }
            await feed.close()
        }
    }

    func refreshPermission(request: Bool = false) {
        guard !requestingPermission else { return }
        requestingPermission = request
        permissionTask?.cancel()
        permissionTask = Task {
            do {
                let status = if request { try await delivery.requestAuthorization() } else { await delivery.authorizationStatus() }
                guard !Task.isCancelled else { return }
                requestingPermission = false
                send(0, Self.permissionCode(status))
            } catch {
                guard !Task.isCancelled else { return }
                requestingPermission = false
                send(2, error.localizedDescription)
            }
        }
    }

    func clicked(_ url: URL) {
        if callback == nil { launchURLs.append(url) }
        else { send(1, url.absoluteString) }
    }

    private func receive(
        _ occurrences: [BackendXPCNotification], cursor: BackendXPCCursor,
        scope: UUID, connection: XPCBackendConnection
    ) async {
        guard isCurrent(scope, cursor), await delivery.authorizationStatus().allowsDelivery else { return }
        for occurrence in occurrences {
            guard isCurrent(scope, cursor), await connection.isCurrentNotificationPeer(cursor),
                  isCurrent(scope, cursor) else { return }
            if let event = occurrence.event { try? await delivery.deliver(event) }
        }
    }

    private func isCurrent(_ scope: UUID, _ cursor: BackendXPCCursor) -> Bool {
        !Task.isCancelled && activeScope == scope && cursor.generation.configuration == scope
    }

    @objc private func didBecomeActive() { refreshPermission() }

    func send(_ event: Int32, _ value: String) {
        value.withCString { callback?(event, $0) }
    }

    private static func permissionCode(_ status: LocalNotificationAuthorizationStatus) -> String {
        switch status {
        case .notDetermined: "needed"
        case .denied: "denied"
        case .authorized: "allowed"
        case .provisional: "quiet"
        case .ephemeral: "session"
        case .unknown: "unknown"
        }
    }
}

@_cdecl("gh_macos_notifications_listen")
func ghMacOSNotificationsListen(_ callback: @escaping FrontendNotifications.Callback) {
    MainActor.assumeIsolated {
        // Queue the initial permission and cold-click callbacks outside GPUI's installation turn.
        Task { FrontendNotifications.current?.listen(callback) }
    }
}

@_cdecl("gh_macos_notifications_scope")
func ghMacOSNotificationsScope(_ scope: UnsafePointer<CChar>?) {
    MainActor.assumeIsolated {
        FrontendNotifications.current?.activate(scope.flatMap { UUID(uuidString: String(cString: $0)) })
    }
}

@_cdecl("gh_macos_notifications_permission")
func ghMacOSNotificationsPermission(_ request: Bool) {
    MainActor.assumeIsolated { FrontendNotifications.current?.refreshPermission(request: request) }
}

@_cdecl("gh_macos_notifications_system_settings")
func ghMacOSNotificationsSystemSettings() {
#if !FRONTEND_RENDER_FIXTURE
    MainActor.assumeIsolated {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.notifications") {
            NSWorkspace.shared.open(url)
        }
    }
#endif
}
