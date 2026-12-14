import Foundation

struct ActionsInsightsService: Sendable {
    private let client: URLSessionGitHubAPIClient

    private let jobsCaches = CredentialCache<ActionsInsightsJobLoader.Cache>()

    init(client: URLSessionGitHubAPIClient) {
        self.client = client
    }

    func loadInsights(
        repository: GitHubRepository,
        workflow: ActionsWorkflowItem,
        jobName: String?,
        period: ActionsInsightsPeriod,
        maximumWorkflowRunCount: Int,
        maximumJobPageCount: Int,
        calendar: Calendar,
        asOf: Date
    ) async throws -> ActionsInsightsDashboard {
        let pinned = try client.pinCredentials()
        let jobsCache = await jobsCaches.value(for: pinned.session) { ActionsInsightsJobLoader.Cache() }
        let dateInterval = period.dateInterval(containing: asOf, calendar: calendar)
        let aggregator = ActionsInsightsAggregator()

        do {
            let runFetch = try await ActionsInsightsWorkflowRunLoader(
                client: pinned.client,
                maximumWorkflowRunCount: max(maximumWorkflowRunCount, 1)
            ).load(repository: repository, workflow: workflow, dateInterval: dateInterval)
            let trimmedJobName = jobName?.trimmingCharacters(in: .whitespacesAndNewlines)

            if let trimmedJobName, !trimmedJobName.isEmpty {
                let jobFetch = try await ActionsInsightsJobLoader(
                    client: pinned.client,
                    maximumJobPageCount: max(maximumJobPageCount, 1)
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
