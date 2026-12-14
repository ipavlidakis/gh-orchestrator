import Foundation
import GHOrchestratorCore
import Synchronization

/// Retains intermediate scope removals while the app coalesces settings into the next helper configuration.
final class BackendXPCSettingsChanges: Sendable {
    private struct Pending {
        var changed = false
        var dashboardScope = UUID()
        var notificationScope = UUID()
        var retiredScopes: Set<RepositoryNotificationBaseline.Scope> = []
        var current: BackendXPCConfigurationChange?
        var acknowledged = false
    }

    private let pending = Mutex(Pending())

    func record(from old: AppSettings, to new: AppSettings) {
        let previousConfiguration = BackendXPCConfiguration(old)
        let nextConfiguration = BackendXPCConfiguration(new)
        let dashboardChanged = nextConfiguration.changesDashboardListing(from: previousConfiguration)
        let notificationsChanged = nextConfiguration.changesNotifications(from: previousConfiguration)
        guard dashboardChanged || notificationsChanged else { return }
        let previous = previousConfiguration.notificationSubscriptions.map(\.settings)
        let next = nextConfiguration.notificationSubscriptions.map(\.settings)
        let retired = RepositoryNotificationBaseline.retiredScopes(from: previous, to: next)
        pending.withLock {
            $0.changed = true
            if dashboardChanged { $0.dashboardScope = UUID() }
            if notificationsChanged { $0.notificationScope = UUID() }
            $0.retiredScopes.formUnion(retired)
        }
    }

    func next(_ configuration: BackendXPCConfiguration, force: Bool) -> BackendXPCConfigurationChange? {
        pending.withLock {
            guard force || $0.changed || $0.current == nil else { return nil }
            if !$0.acknowledged, let current = $0.current {
                $0.retiredScopes.formUnion(current.retiredNotificationScopes)
            }
            let change = BackendXPCConfigurationChange(
                id: UUID(), dashboardScope: $0.dashboardScope, notificationScope: $0.notificationScope,
                configuration: configuration, retiredNotificationScopes: $0.retiredScopes
            )
            $0.changed = false
            $0.current = change
            $0.retiredScopes.removeAll()
            $0.acknowledged = false
            return change
        }
    }

    func acknowledge(_ id: UUID) {
        pending.withLock {
            if $0.current?.id == id { $0.acknowledged = true }
        }
    }

    func isCurrentDashboard(_ id: UUID) -> Bool { pending.withLock { $0.dashboardScope == id } }

    func isCurrentNotification(_ id: UUID) -> Bool { pending.withLock { $0.notificationScope == id } }
}
