#if RUST_BACKEND_BRIDGE
import CryptoKit
import Foundation
import GHOrchestratorCore

enum RustBackendSchedulerCodec {
    typealias Input = RustBackendSettingsCodec.Input

    static func configuration(
        _ change: BackendXPCConfigurationChange, dashboard: BackendXPCGeneration, notifications: BackendXPCGeneration
    ) throws -> Data {
        let config = change.configuration
        let repositories = config.category == .observed ? config.repositories : []
        let subscriptions = config.notificationSubscriptions
        guard repositories.count <= 16, subscriptions.count <= 16, change.retiredNotificationScopes.count <= 96 else {
            throw BackendXPCFailure.capacityExceeded
        }
        guard let pageSize = UInt8(exactly: config.pageSize), (1...100).contains(pageSize) else {
            throw BackendXPCFailure.invalidMessage
        }
        var bytes = Data()
        append(dashboard, to: &bytes)
        append(notifications, to: &bytes)
        bytes.append(contentsOf: [RustBackendDashboardCodec.category(config.category), pageSize])
        RustBackendDashboardCodec.append(Int64(config.pollInterval), to: &bytes)
        bytes.append(UInt8(repositories.count))
        for repository in repositories {
            try RustBackendDashboardCodec.append(repository.fullName, to: &bytes)
        }
        bytes.append(UInt8(subscriptions.count))
        for subscription in subscriptions {
            try RustBackendDashboardCodec.append(subscription.repository.fullName, to: &bytes)
            var triggers: UInt8 = 0
            for value in subscription.settings.enabledTriggers {
                triggers |= 1 << (try trigger(value))
            }
            bytes.append(triggers)
        }
        let retired = change.retiredNotificationScopes.sorted {
            ($0.repositoryID, $0.trigger.rawValue) < ($1.repositoryID, $1.trigger.rawValue)
        }
        bytes.append(UInt8(retired.count))
        for scope in retired {
            try RustBackendDashboardCodec.append(scope.repositoryID, to: &bytes)
            bytes.append(try trigger(scope.trigger))
        }
        guard bytes.count <= 4096 else { throw BackendXPCFailure.capacityExceeded }
        return bytes
    }

    static func refresh(_ generation: BackendXPCGeneration, afterMutation: Bool) -> Data {
        var bytes = Data()
        append(generation, to: &bytes)
        bytes.append(afterMutation ? 1 : 0)
        return bytes
    }

    static func dashboard(
        _ bytes: Data, incarnation: UUID, generation: BackendXPCGeneration, category: BackendXPCDashboardCategory,
        milliseconds: UInt64, after: BackendXPCCursor?
    ) throws -> (BackendXPCCursor, BackendXPCDelivery) {
        var input = Input(bytes)
        let revision = try input.integer(UInt64.self)
        let current = BackendXPCCursor(incarnation: incarnation, generation: generation, scope: .dashboard(category), revision: revision)
        if after == current { return (current, .events([])) }
        let status = try input.byte()
        let failure = status == 2 ? try input.integer(UInt16.self) : nil
        let throttle: BackendXPCThrottle?
        if status == 3 {
            let buckets: [BackendXPCThrottle.Bucket] = [.rest, .graphQL, .secondary]
            let bucket = Int(try input.byte())
            guard buckets.indices.contains(bucket) else { throw BackendXPCFailure.invalidMessage }
            let deadline = try input.integer(UInt64.self)
            let remaining = deadline > milliseconds ? deadline - milliseconds : 0
            throttle = .init(bucket: buckets[bucket], retryAt: Date(timeIntervalSinceNow: Double(remaining) / 1_000))
        } else {
            throttle = nil
        }
        let encodedRows = try Data(input.take(input.remaining))
        guard case .listing(let listing) = try RustBackendDashboardCodec.decode(
            .listing(generation, category), bytes: encodedRows, incarnation: incarnation
        ) else { throw BackendXPCFailure.invalidMessage }

        let snapshot: BackendXPCDashboardSnapshot
        switch status {
        case 0: snapshot = .loading(lastGood: listing.rows)
        case 1: snapshot = listing
        case 2: snapshot = .stale(lastGood: listing.rows, reason: failure == 403 ? .denied : .unavailable)
        case 3:
            guard let throttle else { throw BackendXPCFailure.invalidMessage }
            snapshot = .throttled(lastGood: listing.rows, throttle: throttle)
        default: throw BackendXPCFailure.invalidMessage
        }
        return (current, .snapshot(.init(cursor: current, update: .snapshot(.dashboard(snapshot)))))
    }

    static func after(_ after: BackendXPCCursor?, in scope: BackendXPCScope = .notifications) -> Data {
        guard let after, after.scope == scope else { return Data() }
        var bytes = Data()
        RustBackendDashboardCodec.append(after.incarnation, to: &bytes)
        RustBackendDashboardCodec.append(after.generation.account, to: &bytes)
        append(after.generation, to: &bytes)
        RustBackendDashboardCodec.append(after.revision, to: &bytes)
        return bytes
    }

    static func notifications(_ bytes: Data) throws -> (BackendXPCCursor, BackendXPCDelivery) {
        var input = Input(bytes)
        let checkpoint = try cursor(&input)
        let delivery: BackendXPCDelivery
        switch try input.byte() {
        case 0:
            delivery = .snapshot(.init(cursor: try cursor(&input), update: .snapshot(.notifications)))
        case 1:
            let count = Int(try input.byte())
            guard count <= 3 else { throw BackendXPCFailure.invalidMessage }
            delivery = .events(try (0..<count).map { _ in try occurrence(&input) })
        default:
            throw BackendXPCFailure.invalidMessage
        }
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        return (checkpoint, delivery)
    }

    private static func occurrence(_ input: inout Input) throws -> BackendXPCEvent {
        let checkpoint = try cursor(&input)
        let unix = try input.integer(UInt64.self)
        let kind: BackendXPCNotification.Kind
        let trigger: RepositoryNotificationTrigger
        switch try input.byte() {
        case 0: (kind, trigger) = (.approved, .approval)
        case 1: (kind, trigger) = (.changesRequested, .changesRequested)
        default: throw BackendXPCFailure.invalidMessage
        }
        let parts = try input.text().split(separator: "/", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts.contains(where: \.isEmpty) else { throw BackendXPCFailure.invalidMessage }
        let number = try input.integer(Int64.self)
        let title = try input.text()
        guard number > 0, let url = URL(string: try input.text()), let target = URL(string: try input.text()) else {
            throw BackendXPCFailure.invalidMessage
        }
        let author = try input.flag() ? input.text() : nil
        let repository = ObservedRepository(owner: String(parts[0]), name: String(parts[1]))
        let event = RepositoryNotificationEvent(
            trigger: trigger, repository: repository, pullRequestNumber: Int(number), pullRequestTitle: title,
            pullRequestURL: url, targetURL: target, authorLogin: author
        )
        let digest = SHA256.hash(data: after(checkpoint))
        let identifier = Data(digest.prefix(16)).withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
        let notification = BackendXPCNotification(
            id: identifier, address: .init(owner: repository.owner, repository: repository.name, number: Int(number)),
            kind: kind, occurredAt: Date(timeIntervalSince1970: Double(unix) / 1_000), event: event
        )
        return .init(cursor: checkpoint, update: .notification(notification))
    }

    private static func cursor(_ input: inout Input) throws -> BackendXPCCursor {
        func uuid(_ input: inout Input) throws -> UUID {
            try input.take(16).withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
        }
        let incarnation = try uuid(&input)
        let generation = try BackendXPCGeneration(
            account: uuid(&input), configuration: uuid(&input), epoch: input.integer(UInt64.self)
        )
        return .init(incarnation: incarnation, generation: generation, scope: .notifications, revision: try input.integer(UInt64.self))
    }

    private static func append(_ generation: BackendXPCGeneration, to bytes: inout Data) {
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
    }

    private static func trigger(_ trigger: RepositoryNotificationTrigger) throws -> UInt8 {
        switch trigger {
        case .approval: 0
        case .changesRequested: 1
        default: throw BackendXPCFailure.invalidMessage
        }
    }
}
#endif
