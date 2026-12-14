import Foundation

/// Loads success, failure, and duration metrics for GitHub Actions workflows and jobs.
public struct ActionsInsightsService: Sendable {
    private let client: URLSessionGitHubAPIClient
    private let maximumWorkflowRunCount: Int
    private let maximumJobPageCount: Int

    private let jobsCaches = CredentialCache<ActionsInsightsJobLoader.Cache>()

    init(
        client: URLSessionGitHubAPIClient,
        maximumWorkflowRunCount: Int,
        maximumJobPageCount: Int
    ) {
        self.client = client
        self.maximumWorkflowRunCount = max(maximumWorkflowRunCount, 1)
        self.maximumJobPageCount = max(maximumJobPageCount, 1)
    }

    /// Fetches a workflow's runs in the selected period and reports metrics for completed records.
    ///
    /// Supply a job name to report only matching jobs. Matching is case-insensitive and ignores
    /// leading and trailing whitespace in the supplied name. A nil or blank name selects workflow
    /// runs. Daily buckets use the supplied calendar. Check the returned fetch-limit indicators
    /// before treating the metrics as complete.
    ///
    /// Throws an Actions insights error for failed requests or invalid data, or a GitHub client
    /// error if the credential session could not be pinned. Task cancellation propagates.
    public func loadInsights(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        jobName: String?,
        period: ActionsInsightsPeriod,
        now: Date,
        calendar: Calendar
    ) async throws -> ActionsInsightsDashboard {
        let pinned = try client.pinCredentials()
        let jobsCache = await jobsCaches.value(for: pinned.session) { ActionsInsightsJobLoader.Cache() }
        let dateInterval = period.dateInterval(containing: now, calendar: calendar)
        let aggregator = ActionsInsightsAggregator()

        do {
            let runFetch = try await ActionsInsightsWorkflowRunLoader(
                client: pinned.client,
                maximumWorkflowRunCount: maximumWorkflowRunCount
            ).load(repository: repository, workflow: workflow, dateInterval: dateInterval)
            let trimmedJobName = jobName?.trimmingCharacters(in: .whitespacesAndNewlines)

            if let trimmedJobName, !trimmedJobName.isEmpty {
                let jobFetch = try await ActionsInsightsJobLoader(
                    client: pinned.client,
                    maximumJobPageCount: maximumJobPageCount
                ).load(
                    repository: repository,
                    runs: runFetch.runs,
                    matchingJobName: trimmedJobName,
                    jobsCache: jobsCache
                )
                return aggregator.dashboard(
                    dateInterval: dateInterval,
                    calendar: calendar,
                    records: jobFetch.records,
                    workflowRunCapped: runFetch.isCapped,
                    jobCapped: jobFetch.isCapped
                )
            }

            return aggregator.dashboard(
                dateInterval: dateInterval,
                calendar: calendar,
                records: runFetch.runs.map(\.record),
                workflowRunCapped: runFetch.isCapped,
                jobCapped: false
            )
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            switch error {
            case .invalidResponse(let message):
                throw ActionsInsightsError.invalidResponse(
                    repository: repository,
                    workflowName: workflow.name,
                    message: message
                )
            default:
                throw ActionsInsightsError.requestFailed(
                    repository: repository,
                    workflowName: workflow.name,
                    message: error.displayMessage,
                    underlying: error
                )
            }
        } catch let error as ActionsInsightsError {
            throw error
        } catch {
            throw ActionsInsightsError.requestFailed(
                repository: repository,
                workflowName: workflow.name,
                message: error.localizedDescription
            )
        }
    }
}
