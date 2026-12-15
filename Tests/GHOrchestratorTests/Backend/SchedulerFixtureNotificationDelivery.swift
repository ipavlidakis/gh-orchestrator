#if RUST_BACKEND_BRIDGE_TESTS
import GHOrchestratorCore
@testable import GHOrchestrator

/// Used by the signed scheduler fixture through the app's normal batch delivery extension.
@MainActor
final class SchedulerFixtureNotificationDelivery: LocalNotificationDelivering {
    private var holdNext = false
    private var authorization: CheckedContinuation<Void, Never>?
    private(set) var authorizationReturns = 0
    private(set) var posted: [RepositoryNotificationEvent] = []

    var authorizationIsHeld: Bool { authorization != nil }

    func holdNextAuthorization() {
        precondition(authorization == nil && !holdNext)
        holdNext = true
    }

    /// Call before canceling or awaiting delivery during cleanup, even if the hold was not reached.
    func releaseAuthorization() {
        holdNext = false
        let held = authorization
        authorization = nil
        held?.resume()
    }

    func authorizationStatus() async -> LocalNotificationAuthorizationStatus {
        if holdNext {
            holdNext = false
            await withCheckedContinuation { authorization = $0 }
        }
        authorizationReturns += 1
        return .authorized
    }

    func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { .authorized }

    func deliver(_ event: RepositoryNotificationEvent) async throws {
        posted.append(event)
    }

    func deliverPreview(_ event: RepositoryNotificationEvent) async throws {}
}
#endif
