import Foundation

/// The client supplies the active verified peer. Applying a response is atomic, so a failed batch
/// cannot partially advance the checkpoint or deliver notification occurrences twice.
struct BackendXPCReplay: Sendable {
    enum Applied: Equatable {
        case kept
        case changed(notifications: [BackendXPCNotification])
        case resyncRequired
    }

    let scope: BackendXPCScope
    private(set) var cursor: BackendXPCCursor?
    private(set) var snapshot: BackendXPCSnapshot?
    private(set) var dashboardRefreshedAt: Date?

    mutating func apply(_ delivery: BackendXPCDelivery, from peer: BackendXPCPeer) -> Applied {
        switch delivery {
        case .snapshot(let event):
            guard event.cursor.scope == scope, event.cursor.incarnation == peer.incarnation,
                  case .snapshot(let value) = event.update, matchesScope(value) else { return .resyncRequired }
            if let cursor, cursor.incarnation == event.cursor.incarnation {
                if event.cursor.generation.epoch < cursor.generation.epoch { return .kept }
                if event.cursor.generation.epoch == cursor.generation.epoch {
                    guard event.cursor.generation == cursor.generation else { return .resyncRequired }
                    if event.cursor.revision <= cursor.revision { return .kept }
                }
            }
            cursor = event.cursor
            snapshot = value
            dashboardRefreshedAt = event.dashboardRefreshedAt
            return .changed(notifications: [])
        case .events(let events):
            guard let initial = cursor, initial.incarnation == peer.incarnation else { return .resyncRequired }
            var last = initial
            var value = snapshot
            var refreshedAt = dashboardRefreshedAt
            var notifications: [BackendXPCNotification] = []
            for event in events {
                let next = event.cursor
                guard next.incarnation == last.incarnation, next.scope == scope else { return .resyncRequired }
                if next.generation.epoch < last.generation.epoch { continue }
                guard next.generation == last.generation else { return .resyncRequired }
                if next.revision <= last.revision { continue }
                guard next.revision - last.revision == 1 else { return .resyncRequired }
                switch event.update {
                case .snapshot(let nextValue):
                    guard matchesScope(nextValue) else { return .resyncRequired }
                    value = nextValue
                    refreshedAt = event.dashboardRefreshedAt
                case .notification(let occurrence):
                    guard scope == .notifications else { return .resyncRequired }
                    notifications.append(occurrence)
                case .diagnostic(let diagnostic):
                    guard scope == .diagnostics, case .diagnostics(let records) = value else { return .resyncRequired }
                    value = .diagnostics(Array(([diagnostic] + records).prefix(100)))
                }
                last = next
            }
            guard last != initial else { return .kept }
            cursor = last
            snapshot = value
            dashboardRefreshedAt = refreshedAt
            return .changed(notifications: notifications)
        }
    }

    private func matchesScope(_ value: BackendXPCSnapshot) -> Bool {
        switch (scope, value) {
        case (.dashboard, .dashboard), (.notifications, .notifications), (.diagnostics, .diagnostics), (.status, .status),
             (.pullRequest, .invalidation), (.actions, .invalidation), (.repositories, .invalidation): true
        default: false
        }
    }
}
