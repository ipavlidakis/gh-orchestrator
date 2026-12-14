public extension GitHubClient {
    /// Lists the Actions workflows available in a repository.
    var workflows: ActionsWorkflowListService {
        ActionsWorkflowListService(client: api)
    }

    /// Requests a retry for an Actions job using the current credentials.
    var workflowJobRetries: ActionsJobRetryService {
        ActionsJobRetryService(client: api)
    }

    /// Creates a job-name reader. The service uses a minimum sample limit of one workflow run.
    func workflowJobs(runSampleLimit: Int) -> ActionsWorkflowJobListService {
        ActionsWorkflowJobListService(client: api, runSampleLimit: runSampleLimit)
    }

    /// Creates a service that adds workflow jobs to pull request snapshots.
    ///
    /// Retain the service to reuse completed jobs across refreshes. The cache uses the credentials for each read.
    func actionsJobsEnrichment() -> ActionsJobsEnrichmentService {
        ActionsJobsEnrichmentService(client: api)
    }

    /// Creates a service that summarizes workflow or job history within the supplied request limits.
    ///
    /// Retain the service to reuse fetched jobs. The workflow run limit applies to each load.
    /// GraphQL reads up to 100 check runs per workflow run. The job page limit applies to REST fallback.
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
