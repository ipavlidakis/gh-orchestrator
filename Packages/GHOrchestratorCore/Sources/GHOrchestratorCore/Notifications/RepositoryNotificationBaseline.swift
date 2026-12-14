/// Last complete poll data for each enabled repository and trigger.
public struct RepositoryNotificationBaseline: Sendable {
    var repositories: [String: [RepositoryNotificationTrigger: Signal]] = [:]

    public init() {}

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
