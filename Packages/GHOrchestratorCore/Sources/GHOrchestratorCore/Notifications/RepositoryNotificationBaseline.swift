/// Last complete poll data for each enabled repository and trigger.
public struct RepositoryNotificationBaseline: Sendable {
    /// One independently seeded signal for an observed repository.
    public struct Scope: Codable, Hashable, Sendable {
        public let repositoryID: String
        public let trigger: RepositoryNotificationTrigger
    }

    var repositories: [String: [RepositoryNotificationTrigger: Signal]] = [:]

    public init() {}

    /// Finds scopes whose next complete poll must seed a baseline after this settings transition.
    public static func retiredScopes(
        from previous: [RepositoryNotificationSettings], to next: [RepositoryNotificationSettings]
    ) -> Set<Scope> {
        let current = Dictionary(next.filter(\.enabled).map { ($0.repositoryID, $0) }, uniquingKeysWith: { first, _ in first })
        return Set(previous.filter(\.enabled).flatMap { old in
            old.enabledTriggers.compactMap { trigger in
                if let new = current[old.repositoryID], new.isTriggerEnabled(trigger),
                   Filters(trigger: trigger, settings: old) == Filters(trigger: trigger, settings: new) { return nil }
                return Scope(repositoryID: old.repositoryID, trigger: trigger)
            }
        })
    }

    /// Discards scopes observed to be removed or changed, including changes coalesced before a poll.
    public mutating func removeScopes(_ scopes: Set<Scope>) {
        for scope in scopes {
            repositories[scope.repositoryID]?[scope.trigger] = nil
            if repositories[scope.repositoryID]?.isEmpty == true { repositories[scope.repositoryID] = nil }
        }
    }

    /// Removes disabled scopes and scopes whose filters have changed. Their next complete poll seeds a baseline.
    public mutating func retainScopes(in settings: [RepositoryNotificationSettings]) {
        let enabled = Dictionary(settings.filter(\.enabled).map { ($0.repositoryID, $0) }, uniquingKeysWith: { first, _ in first })
        for repositoryID in Array(repositories.keys) {
            guard let settings = enabled[repositoryID] else {
                repositories[repositoryID] = nil
                continue
            }
            let retained = repositories[repositoryID]?.filter { trigger, signal in
                settings.isTriggerEnabled(trigger) && signal.filters == Filters(trigger: trigger, settings: settings)
            }
            repositories[repositoryID] = retained?.isEmpty == false ? retained : nil
        }
    }

    struct Signal: Sendable {
        let filters: Filters
        var pullRequests: [Int: PullRequest] = [:]
    }

    struct PullRequest: Sendable {
        var reviewStatus: ReviewStatus = .none
        var seenComments: Set<String> = []
        var runs: [Int: Run] = [:]
    }

    struct Run: Sendable {
        let attempt: Int
        var completed = false
        var completedJobs: Set<Int> = []
    }

    struct Filters: Equatable, Sendable {
        let workflows: Set<String>
        let jobs: [String: Set<String>]

        init(trigger: RepositoryNotificationTrigger, settings: RepositoryNotificationSettings) {
            workflows = trigger == .workflowRunCompleted || trigger == .workflowJobCompleted ? Set(settings.workflowNameFilters) : []
            jobs = trigger == .workflowJobCompleted ? settings.workflowJobNameFiltersByWorkflowName.mapValues(Set.init) : [:]
        }
    }
}
