import Foundation

public struct RepositoryNotificationEventEvaluator: Sendable {
    public init() {}

    /// Advances complete scopes while retaining the last good data for missing or incomplete scopes.
    /// The first complete result for a scope seeds its baseline quietly.
    public func evaluate(
        previousBaseline: RepositoryNotificationBaseline?,
        snapshots: [RepositoryNotificationSnapshot],
        settings: [RepositoryNotificationSettings]
    ) -> (baseline: RepositoryNotificationBaseline, events: [RepositoryNotificationEvent]) {
        var baseline = previousBaseline ?? RepositoryNotificationBaseline()
        baseline.retainScopes(in: settings)
        var events: [RepositoryNotificationEvent] = []

        for snapshot in snapshots {
            let repositoryID = snapshot.repository.normalizedLookupKey
            guard let settings = settings.first(where: { $0.repositoryID == repositoryID && $0.enabled }) else { continue }
            var signals = baseline.repositories[repositoryID, default: [:]]
            let previousCreation = signals[.pullRequestCreated]
            var eventsByPullRequest: [Int: [RepositoryNotificationEvent]] = [:]
            for trigger in RepositoryNotificationTrigger.allCases
            where settings.isTriggerEnabled(trigger) && snapshot.completeTriggers.contains(trigger) {
                let previousSignal = signals[trigger]
                var signal = RepositoryNotificationBaseline.Signal(filters: .init(trigger: trigger, settings: settings))
                for pullRequest in snapshot.pullRequests {
                    let previous = previousSignal?.pullRequests[pullRequest.number]
                    var next = previous ?? RepositoryNotificationBaseline.PullRequest()
                    let createdThisPoll = previousCreation.map {
                        $0.pullRequests[pullRequest.number] == nil
                    } == true && snapshot.completeTriggers.contains(.pullRequestCreated)
                    let changes = compare(
                        trigger: trigger, pullRequest: pullRequest, repository: snapshot.repository,
                        settings: settings, state: &next, isNew: previous == nil
                    )
                    signal.pullRequests[pullRequest.number] = next

                    // Newly observed PRs seed every other trigger quietly.
                    if previousSignal != nil && (trigger == .pullRequestCreated || (previous != nil && !createdThisPoll)) {
                        eventsByPullRequest[pullRequest.number, default: []].append(contentsOf: changes)
                    }
                }
                signals[trigger] = signal
            }
            baseline.repositories[repositoryID] = signals
            events += snapshot.pullRequests.flatMap { eventsByPullRequest[$0.number] ?? [] }
        }
        return (baseline, events)
    }

    private func compare(
        trigger: RepositoryNotificationTrigger,
        pullRequest: RepositoryNotificationPullRequest,
        repository: ObservedRepository,
        settings: RepositoryNotificationSettings,
        state: inout RepositoryNotificationBaseline.PullRequest,
        isNew: Bool
    ) -> [RepositoryNotificationEvent] {
        let event = EventContext(trigger: trigger, repository: repository, pullRequest: pullRequest)
        switch trigger {
        case .pullRequestCreated:
            return isNew ? [event.make()] : []
        case .approval, .changesRequested:
            let previous = state.reviewStatus
            state.reviewStatus = pullRequest.reviewStatus
            let target: ReviewStatus = trigger == .approval ? .approved : .changesRequested
            return previous != target && state.reviewStatus == target ? [event.make()] : []
        case .newUnresolvedReviewComment:
            return pullRequest.comments.compactMap { comment in
                guard state.seenComments.insert(comment.id).inserted else { return nil }
                return event.make(comment: comment)
            }
        case .workflowRunCompleted, .workflowJobCompleted:
            return compareWorkflows(event: event, settings: settings, state: &state)
        }
    }

    private func compareWorkflows(
        event: EventContext,
        settings: RepositoryNotificationSettings,
        state: inout RepositoryNotificationBaseline.PullRequest
    ) -> [RepositoryNotificationEvent] {
        var events: [RepositoryNotificationEvent] = []
        for run in event.pullRequest.workflowRuns where settings.matchesWorkflowName(run.name) {
            let attempt = event.pullRequest.workflowAttempts[run.id] ?? 0
            let previous = state.runs[run.id]
            guard attempt >= (previous?.attempt ?? 0) else { continue }
            var next = previous.flatMap { $0.attempt == attempt ? $0 : nil } ?? .init(attempt: attempt)

            if event.trigger == .workflowRunCompleted {
                if !next.completed && run.status.caseInsensitiveCompare("completed") == .orderedSame {
                    next.completed = true
                    events.append(event.make(run: run, attempt: attempt))
                }
            } else {
                for job in run.jobs where job.status.caseInsensitiveCompare("completed") == .orderedSame {
                    if settings.matchesWorkflowJobName(job.name, workflowName: run.name),
                       next.completedJobs.insert(job.id).inserted {
                        events.append(event.make(run: run, attempt: attempt, job: job))
                    }
                }
            }

            state.runs[run.id] = next
        }
        return events
    }

    private struct EventContext {
        let trigger: RepositoryNotificationTrigger
        let repository: ObservedRepository
        let pullRequest: RepositoryNotificationPullRequest

        func make(
            comment: UnresolvedReviewCommentItem? = nil,
            run: WorkflowRunItem? = nil,
            attempt: Int? = nil,
            job: ActionJobItem? = nil
        ) -> RepositoryNotificationEvent {
            RepositoryNotificationEvent(
                trigger: trigger, repository: repository, pullRequestNumber: pullRequest.number,
                pullRequestTitle: pullRequest.title, pullRequestURL: pullRequest.url,
                targetURL: comment?.url ?? job?.detailsURL ?? run?.detailsURL ?? pullRequest.url,
                authorLogin: pullRequest.authorLogin, commentBodyText: comment?.bodyText,
                commentFilePath: comment?.filePath, commentAuthorLogin: comment?.authorLogin,
                workflowRunID: run?.id, workflowRunAttempt: attempt, workflowName: run?.name,
                workflowConclusion: run?.conclusion, workflowJobID: job?.id,
                workflowJobName: job?.name, workflowJobConclusion: job?.conclusion
            )
        }
    }
}
