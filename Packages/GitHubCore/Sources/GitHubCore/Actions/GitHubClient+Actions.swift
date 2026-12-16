import GitHubCoreModels
import Foundation

public extension GitHubClient {
    /// Returns enriched pull requests in snapshot order.
    ///
    /// Each workflow run's jobs are loaded once per call. Completed job lists may be reused while
    /// their check snapshots and credential session still match.
    /// Throws `ActionsJobsEnrichmentError` if a required job list cannot be loaded.
    /// Errors from the caller's credential source and task cancellation propagate.
    func enrichPullRequests(
        from snapshots: [RepositoryPullRequestSnapshot]
    ) async throws -> [PullRequestItem] {
        try await actionsJobsEnrichmentService.enrichPullRequests(from: snapshots, client: api)
    }

    /// Fetches a workflow's runs in the selected period and reports metrics for completed records.
    ///
    /// Supply a job name to report only matching jobs. Matching is case-insensitive and ignores
    /// leading and trailing whitespace in the supplied name. A nil or blank name selects workflow
    /// runs. The supplied calendar determines the reporting interval and daily buckets. When
    /// `asOf` is nil, the interval uses the clock supplied when creating the client.
    ///
    /// Both limits have a minimum of one. The workflow run limit applies to this load, and the
    /// job page limit applies per run when reading jobs over REST. GraphQL reads up to 100 check
    /// runs per workflow run. Check the returned fetch-limit indicators before treating the metrics
    /// as complete.
    ///
    /// Throws `ActionsInsightsError` for failed requests or invalid data.
    /// Errors from the caller's credential source and task cancellation propagate.
    func loadActionsInsights(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        jobName: String? = nil,
        period: ActionsInsightsPeriod,
        maximumWorkflowRunCount: Int,
        maximumJobPageCount: Int,
        calendar: Calendar,
        asOf: Date? = nil
    ) async throws -> ActionsInsightsDashboard {
        try await actionsInsightsService.loadInsights(
            repository: repository,
            workflow: workflow,
            jobName: jobName,
            period: period,
            maximumWorkflowRunCount: maximumWorkflowRunCount,
            maximumJobPageCount: maximumJobPageCount,
            calendar: calendar,
            asOf: asOf ?? now(),
            client: api
        )
    }
}
