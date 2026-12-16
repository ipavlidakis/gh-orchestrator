import GitHubCoreModels
struct WorkflowRunJobs {
    let client: any GitHubAPIClient

    func load(repository: GitHubRepository, runID: Int, attempt: Int? = nil) async throws -> [ActionsJobsResponseDTO.JobDTO] {
        let runPath = "/repos/\(repository.fullName)/actions/runs/\(runID)"
        let path = attempt.map { "\(runPath)/attempts/\($0)/jobs" } ?? "\(runPath)/jobs"
        var jobs: [ActionsJobsResponseDTO.JobDTO] = []
        var seenIDs = Set<Int>()
        var page = 1
        var expectedCount: Int?

        while true {
            try Task.checkCancellation()
            let response: ActionsJobsResponseDTO = try await client.get(
                page == 1 ? path : "\(path)?page=\(page)", operation: "listWorkflowRunJobs"
            )
            let newJobs = response.jobs.filter { seenIDs.insert($0.id).inserted }
            jobs.append(contentsOf: newJobs)
            if attempt != nil {
                guard let count = response.totalCount, count == (expectedCount ?? count),
                      newJobs.count == response.jobs.count, jobs.count <= count else {
                    throw GitHubAPIClientError.invalidResponse(message: "GitHub returned an incomplete workflow attempt job list.")
                }
                expectedCount = count
            }
            let hasMore = response.totalCount.map { jobs.count < $0 } ?? (response.jobs.count == 30)
            guard hasMore else { return jobs }
            guard !newJobs.isEmpty else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub returned an incomplete workflow job list.")
            }
            page += 1
        }
    }
}
