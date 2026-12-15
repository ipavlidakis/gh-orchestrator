#if RUST_BACKEND_BRIDGE_TESTS
import Foundation
@testable import GHOrchestrator

/// Fresh per Swift-reference run. Wait for the expected deadlines to be registered
/// before advancing time across an initial configuration or restart.
actor SchedulerFixtureClock {
    private struct Sleeper {
        let schedule: BackendXPCState.Schedule
        let deadline: Duration
        let continuation: CheckedContinuation<Void, any Error>
    }

    private var now: Duration = .zero
    private var sleepers: [UUID: Sleeper] = [:]

    func deadline(for schedule: BackendXPCState.Schedule) -> Duration? {
        sleepers.values.filter { $0.schedule == schedule }.map(\.deadline).min()
    }

    func bothDeadlinesAre(_ instant: Duration) -> Bool {
        deadline(for: .dashboard) == instant && deadline(for: .notifications) == instant
    }

    func sleep(_ schedule: BackendXPCState.Schedule, for duration: Duration) async throws {
        try Task.checkCancellation()
        guard duration > .zero else { return }
        let id = UUID()
        let deadline = now + duration
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, any Error>) in
                if Task.isCancelled {
                    continuation.resume(throwing: CancellationError())
                } else {
                    sleepers[id] = Sleeper(schedule: schedule, deadline: deadline, continuation: continuation)
                }
            }
        } onCancel: {
            Task { await self.cancel(id) }
        }
        try Task.checkCancellation()
    }

    func advance(to instant: Duration) {
        precondition(instant >= now)
        now = instant
        let due = sleepers.compactMap { $0.value.deadline <= instant ? $0.key : nil }
        for id in due {
            sleepers.removeValue(forKey: id)?.continuation.resume()
        }
    }

    private func cancel(_ id: UUID) {
        sleepers.removeValue(forKey: id)?.continuation.resume(throwing: CancellationError())
    }
}
#endif
