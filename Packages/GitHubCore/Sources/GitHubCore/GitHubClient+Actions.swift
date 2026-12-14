public extension GitHubClient {
    var workflows: ActionsWorkflowListService {
        ActionsWorkflowListService(client: api)
    }

    var workflowJobRetries: ActionsJobRetryService {
        ActionsJobRetryService(client: api)
    }

    func workflowJobs(runSampleLimit: Int) -> ActionsWorkflowJobListService {
        ActionsWorkflowJobListService(client: api, runSampleLimit: runSampleLimit)
    }

    /// Create once per credential session to reuse fetched job data across refreshes.
    func actionsJobsEnrichment() -> ActionsJobsEnrichmentService {
        ActionsJobsEnrichmentService(client: api)
    }

    /// Create once per credential session to reuse fetched job data across requests.
    func actionsInsights(
        maximumWorkflowRunCount: Int,
        maximumJobPageCount: Int
    ) -> ActionsInsightsService {
        ActionsInsightsService(
            client: api,
            maximumWorkflowRunCount: maximumWorkflowRunCount,
            maximumJobPageCount: maximumJobPageCount
        )
    }
}
