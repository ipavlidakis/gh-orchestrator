import Foundation
import GHOrchestratorCore
import Synchronization

/// Retains intermediate scope removals while the app coalesces settings into the next helper configuration.
final class BackendXPCSettingsChanges: Sendable {
    private struct Pending {
        var changed = false
        var retiredScopes: Set<RepositoryNotificationBaseline.Scope> = []
        var current: BackendXPCConfigurationChange?
        var acknowledged = false
    }

    private let pending = Mutex(Pending())

    func record(from old: AppSettings, to new: AppSettings) {
        guard BackendXPCConfiguration(old) != BackendXPCConfiguration(new) else { return }
        let previous = RepositoryNotificationSubscription.enabled(in: old).map(\.settings)
        let next = RepositoryNotificationSubscription.enabled(in: new).map(\.settings)
        let retired = RepositoryNotificationBaseline.retiredScopes(from: previous, to: next)
        pending.withLock {
            $0.changed = true
            $0.retiredScopes.formUnion(retired)
        }
    }

    func next(_ configuration: BackendXPCConfiguration, force: Bool) -> BackendXPCConfigurationChange? {
        pending.withLock {
            guard force || $0.changed || $0.current?.configuration != configuration else { return nil }
            if !$0.acknowledged, let current = $0.current {
                $0.retiredScopes.formUnion(current.retiredNotificationScopes)
            }
            let change = BackendXPCConfigurationChange(
                id: UUID(), configuration: configuration, retiredNotificationScopes: $0.retiredScopes
            )
            $0 = Pending(current: change)
            return change
        }
    }

    func acknowledge(_ id: UUID) {
        pending.withLock {
            if $0.current?.id == id { $0.acknowledged = true }
        }
    }

    func isCurrent(_ id: UUID) -> Bool {
        pending.withLock { !$0.changed && $0.current?.id == id }
    }
}
