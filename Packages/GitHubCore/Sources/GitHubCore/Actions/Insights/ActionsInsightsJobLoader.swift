import GitHubCoreModels
import Foundation

struct ActionsInsightsJobLoader {
    let client: URLSessionGitHubAPIClient
    let maximumJobPageCount: Int

    private let perPage = 100
    private let jobsBatchSize = 50

    func load(
        repository: GitHubRepository,
        runs: [ActionsInsightsWorkflowRunLoader.Run],
        matchingJobName jobName: String,
        jobsCache: Cache
    ) async throws -> (records: [ActionsInsightsRecord], isCapped: Bool) {
        let fetches = try await loadJobs(repository: repository, runs: runs, jobsCache: jobsCache)

        let records = fetches.flatMap { fetch in
            fetch.jobs.compactMap { job in
                job.name.caseInsensitiveCompare(jobName) == .orderedSame ? job.record : nil
            }
        }

        return (records, fetches.contains { $0.isCapped })
    }

    /// Resolves jobs for every run: cache first, then batched GraphQL (many runs per request),
    /// then per-run REST for runs that carry no GraphQL node ID.
    private func loadJobs(
        repository: GitHubRepository,
        runs: [ActionsInsightsWorkflowRunLoader.Run],
        jobsCache: Cache
    ) async throws -> [ActionsInsightsJobResult] {
        var results = [ActionsInsightsJobResult?](repeating: nil, count: runs.count)
        var batchableIndexes: [Int] = []
        var restIndexes: [Int] = []

        for (index, run) in runs.enumerated() {
            if let cached = await jobsCache.fetch(for: cacheKey(repository: repository, run: run)) {
                results[index] = cached
            } else if run.nodeID != nil {
                batchableIndexes.append(index)
            } else {
                restIndexes.append(index)
            }
        }

        let batches = stride(from: 0, to: batchableIndexes.count, by: jobsBatchSize).map {
            Array(batchableIndexes[$0..<min($0 + jobsBatchSize, batchableIndexes.count)])
        }
        let batchResults = try await BoundedConcurrency().map(batches, limit: 4) { indexes in
            let nodeIDs = indexes.compactMap { runs[$0].nodeID }
            let fetches = try await ActionsInsightsJobBatchLoader(client: client).load(nodeIDs: nodeIDs)
            for (index, fetch) in zip(indexes, fetches) where fetch.canCache {
                await jobsCache.store(fetch.result, for: self.cacheKey(repository: repository, run: runs[index]))
            }
            return Array(zip(indexes, fetches))
        }
        for (index, fetch) in batchResults.joined() {
            results[index] = fetch.result
        }

        let restResults = try await BoundedConcurrency().map(restIndexes) { index in
            let fetch = try await self.fetchJobsREST(repository: repository, run: runs[index], jobsCache: jobsCache)
            return (index, fetch)
        }
        for (index, fetch) in restResults {
            results[index] = fetch
        }

        return results.compactMap { $0 }
    }

    /// Rerunning a completed workflow bumps `updated_at`. Each REST page limit identifies
    /// a distinct result for the run, including its fetch-limit indicator.
    private func cacheKey(repository: GitHubRepository, run: ActionsInsightsWorkflowRunLoader.Run) -> Cache.Key {
        Cache.Key(
            repository: repository.fullName.lowercased(),
            runID: run.id,
            completedAt: run.record.completedAt,
            source: run.nodeID.map(Cache.Key.Source.graphQL) ?? .rest(maximumPageCount: maximumJobPageCount)
        )
    }

    private func fetchJobsREST(
        repository: GitHubRepository,
        run: ActionsInsightsWorkflowRunLoader.Run,
        jobsCache: Cache
    ) async throws -> ActionsInsightsJobResult {
        let fetch = try await fetchJobs(repository: repository, runID: run.id)
        let result = ActionsInsightsJobResult(
            jobs: fetch.jobs.map { ActionsInsightsJobResult.Job(name: $0.name, record: ActionsInsightsRecord(job: $0)) },
            isCapped: fetch.isCapped
        )
        await jobsCache.store(result, for: cacheKey(repository: repository, run: run))
        return result
    }

    private func fetchJobs(
        repository: GitHubRepository,
        runID: Int
    ) async throws -> (jobs: [ActionsJobsResponseDTO.JobDTO], isCapped: Bool) {
        var page = 1
        var jobs: [ActionsJobsResponseDTO.JobDTO] = []
        var totalCount: Int?

        while page <= maximumJobPageCount {
            let response: ActionsJobsResponseDTO = try await client.get(
                "/repos/\(repository.fullName)/actions/runs/\(runID)/jobs?per_page=\(perPage)&page=\(page)",
                operation: "listWorkflowRunJobs"
            )

            totalCount = response.totalCount ?? totalCount
            jobs.append(contentsOf: response.jobs)

            guard response.jobs.count == perPage else {
                break
            }

            page += 1
        }

        return (jobs, (totalCount ?? jobs.count) > jobs.count)
    }

    actor Cache {
        struct Key: Hashable, Sendable {
            let repository: String
            let runID: Int
            let completedAt: Date
            let source: Source

            enum Source: Hashable, Sendable {
                case graphQL(nodeID: String)
                case rest(maximumPageCount: Int)
            }
        }

        private let maximumEntryCount = 5_000
        private var entries: [Key: ActionsInsightsJobResult] = [:]

        func fetch(for key: Key) -> ActionsInsightsJobResult? {
            entries[key]
        }

        func store(_ fetch: ActionsInsightsJobResult, for key: Key) {
            if entries.count >= maximumEntryCount, entries[key] == nil {
                entries.removeAll(keepingCapacity: true)
            }

            entries[key] = fetch
        }
    }
}
