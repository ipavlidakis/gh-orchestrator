import Foundation
import GHOrchestratorCore

/// Retains notification baselines across physical reconnects of the same authenticated account.
actor BackendXPCNotificationSchedule {
    private let dataSource: any RepositoryNotificationDataSource
    private let now: @Sendable () -> Date
    private let evaluator = RepositoryNotificationEventEvaluator()
    private var generation: BackendXPCGeneration?
    private var baseline = RepositoryNotificationBaseline()

    init(dataSource: any RepositoryNotificationDataSource, now: @escaping @Sendable () -> Date) {
        self.dataSource = dataSource
        self.now = now
    }

    func configure(_ change: BackendXPCConfigurationChange, generation: BackendXPCGeneration) {
        if let current = self.generation, current.epoch >= generation.epoch { return }
        if self.generation?.account != generation.account { baseline = RepositoryNotificationBaseline() }
        self.generation = generation
        baseline.removeScopes(change.retiredNotificationScopes)
        let subscriptions = RepositoryNotificationSubscription.enabled(in: change.configuration.notificationSettings)
        baseline.retainScopes(in: subscriptions.map(\.settings))
    }

    func poll(_ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration) async throws -> [BackendXPCNotification] {
        let subscriptions = RepositoryNotificationSubscription.enabled(in: configuration.notificationSettings)
        guard self.generation == generation, !subscriptions.isEmpty else { return [] }
        let snapshots = try await dataSource.load(subscriptions)
        try Task.checkCancellation()
        guard self.generation == generation else { throw BackendXPCFailure.staleGeneration }
        let evaluation = evaluator.evaluate(
            previousBaseline: baseline, snapshots: snapshots, settings: subscriptions.map(\.settings)
        )
        baseline = evaluation.baseline
        return evaluation.events.map { BackendXPCNotification(event: $0, occurredAt: now()) }
    }

    func retireAccount(_ account: UUID) {
        guard generation?.account == account else { return }
        generation = nil
        baseline = RepositoryNotificationBaseline()
    }
}

private extension BackendXPCNotification {
    init(event: RepositoryNotificationEvent, occurredAt: Date) {
        let kind: Kind = switch event.trigger {
        case .pullRequestCreated: .pullRequestCreated
        case .approval: .approved
        case .changesRequested: .changesRequested
        case .newUnresolvedReviewComment: .unresolvedReviewComment
        case .workflowRunCompleted: .workflowRunCompleted
        case .workflowJobCompleted: .workflowJobCompleted
        }
        self.init(
            id: UUID(), address: .init(owner: event.repository.owner, repository: event.repository.name, number: event.pullRequestNumber),
            kind: kind, occurredAt: occurredAt, event: event
        )
    }
}
