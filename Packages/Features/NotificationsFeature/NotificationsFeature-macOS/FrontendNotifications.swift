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
                        await self?.receive(occurrences, cursor: cursor, scope: scope) {
                            await connection.isCurrentNotificationPeer(cursor)
                        }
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
        scope: UUID, peerIsCurrent: @MainActor () async -> Bool
    ) async {
        guard isCurrent(scope, cursor), await delivery.authorizationStatus().allowsDelivery else { return }
        for occurrence in occurrences {
            guard isCurrent(scope, cursor), await peerIsCurrent(),
                  isCurrent(scope, cursor) else { return }
            if let event = occurrence.event { try? await delivery.deliver(event) }
        }
    }

    private func isCurrent(_ scope: UUID, _ cursor: BackendXPCCursor) -> Bool {
        !Task.isCancelled && cursor.scope == .notifications && activeScope == scope && cursor.generation.configuration == scope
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
    _ = MainActor.assumeIsolated {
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

#if FRONTEND_RENDER_FIXTURE
@MainActor
final class FixtureNotificationDelivery: LocalNotificationDelivering {
    var status = LocalNotificationAuthorizationStatus.notDetermined
    private(set) var posted: [String] = []

    func authorizationStatus() async -> LocalNotificationAuthorizationStatus { status }

    func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus {
        status = .authorized
        return status
    }

    func deliver(_ event: RepositoryNotificationEvent) async throws { posted.append(event.id) }
    func deliverPreview(_ event: RepositoryNotificationEvent) async throws {}
}
#endif

#if FRONTEND_RENDER_FIXTURE
extension FrontendNotifications {
    func probe() async {
        guard let fixture = delivery as? FixtureNotificationDelivery,
              let url = URL(string: "https://github.com/fixture/project/pull/42?from=alert#discussion_r123")
        else { return }
        let status = fixture.status
        let scope = UUID()
        let oldScope = UUID()
        let address = BackendXPCAddress(owner: "fixture", repository: "project", number: 42)
        let event = RepositoryNotificationEvent(
            trigger: .newUnresolvedReviewComment, repository: ObservedRepository(owner: "fixture", name: "project"),
            pullRequestNumber: 42, pullRequestTitle: "Synthetic review", pullRequestURL: url, targetURL: url
        )
        let occurrence = BackendXPCNotification(
            id: UUID(), address: address, kind: .unresolvedReviewComment, occurredAt: Date(), event: event
        )
        let cursor = BackendXPCCursor(
            incarnation: UUID(), generation: .init(configuration: scope), scope: .notifications, revision: 1
        )
        let before = fixture.posted.count

        activate(scope)
        fixture.status = .denied
        await receive([occurrence], cursor: cursor, scope: scope) { true }
        fixture.status = .authorized
        await receive([occurrence], cursor: cursor, scope: oldScope) { true }
        await receive([occurrence], cursor: cursor, scope: scope) { false }
        let fencesBlocked = fixture.posted.count == before
        await receive([occurrence], cursor: cursor, scope: scope) {
            self.activate(nil)
            return true
        }
        let inFlightBlocked = fixture.posted.count == before
        activate(scope)
        await receive([occurrence], cursor: cursor, scope: scope) { true }
        activate(nil)
        fixture.status = status
        let outcome = "notification probe fences=\(fencesBlocked) in-flight=\(inFlightBlocked) posted=\(fixture.posted.count - before)\n"
        FileHandle.standardError.write(Data(outcome.utf8))
        routeFixtureClick(url)
    }

    func fixturePermission(_ allowed: Bool) {
        guard let fixture = delivery as? FixtureNotificationDelivery else { return }
        fixture.status = allowed ? .authorized : .denied
        NotificationCenter.default.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
    }

    func routeFixtureClick(_ url: URL) {
        NotificationResponseRouter { url in
            FrontendNotifications.current?.clicked(url)
        }.route(userInfo: [LocalNotificationUserInfo.targetURLKey: url.absoluteString])
    }
}

@_cdecl("gh_macos_notifications_fixture_permission")
func ghMacOSNotificationsFixturePermission(_ allowed: Bool) {
    Task { @MainActor in FrontendNotifications.current?.fixturePermission(allowed) }
}

@_cdecl("gh_macos_notifications_fixture_probe")
func ghMacOSNotificationsFixtureProbe() {
    Task { @MainActor in await FrontendNotifications.current?.probe() }
}
#endif
