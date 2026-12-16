import GitHubCoreModels
import Foundation

struct ActionsEnrichmentJobLoader {
    let client: URLSessionGitHubAPIClient

    /// A check run represents one job, not the whole workflow. Cache only terminal
    /// job lists, and invalidate when any sibling check changes (including reruns).
    func load(
        repository: GitHubRepository,
        runKey: RunKey,
        checkRuns: [CheckRunSnapshot],
        cache: Cache
    ) async throws -> [ActionJobItem] {
        let canCache = !checkRuns.isEmpty && checkRuns.allSatisfy {
            $0.status.caseInsensitiveCompare("completed") == .orderedSame && $0.completedAt != nil
        }

        if canCache, let cached = await cache.jobs(for: runKey, checkRuns: checkRuns) {
            return cached
        }

        let jobs = try await fetchJobs(repository: repository, runID: runKey.runID)

        if canCache, !jobs.isEmpty,
           jobs.allSatisfy({ $0.status.caseInsensitiveCompare("completed") == .orderedSame }) {
            await cache.store(jobs, for: runKey, checkRuns: checkRuns)
        }

        return jobs
    }

    func fetchJobs(
        repository: GitHubRepository,
        runID: Int
    ) async throws -> [ActionJobItem] {
        do {
            let jobs = try await WorkflowRunJobs(client: client).load(repository: repository, runID: runID)
            return jobs.map { job in
                ActionJobItem(
                    id: job.id,
                    name: job.name,
                    status: job.status,
                    conclusion: job.conclusion,
                    createdAt: job.createdAt,
                    startedAt: job.startedAt,
                    completedAt: job.completedAt,
                    detailsURL: job.htmlURL,
                    steps: (job.steps ?? []).map { step in
                        ActionStepItem(
                            number: step.number,
                            name: step.name,
                            status: step.status,
                            conclusion: step.conclusion,
                            startedAt: step.startedAt,
                            completedAt: step.completedAt,
                            detailsURL: ActionsStepLinkBuilder.stepURL(jobURL: job.htmlURL, stepNumber: step.number)
                        )
                    }
                )
            }
        } catch is CancellationError {
            throw CancellationError()
        } catch let error as GitHubAPIClientError {
            switch error {
            case .invalidResponse(let message):
                throw ActionsJobsEnrichmentError.invalidWorkflowJobsResponse(
                    repository: repository,
                    runID: runID,
                    message: message
                )
            default:
                throw ActionsJobsEnrichmentError.workflowJobsRequestFailed(
                    repository: repository,
                    runID: runID,
                    message: error.displayMessage,
                    underlying: error
                )
            }
        } catch {
            throw ActionsJobsEnrichmentError.workflowJobsRequestFailed(
                repository: repository,
                runID: runID,
                message: error.localizedDescription
            )
        }
    }

    struct RunKey: Hashable, Sendable {
        let repository: String
        let runID: Int

        init(repository: GitHubRepository, runID: Int) {
            self.repository = repository.fullName.lowercased()
            self.runID = runID
        }
    }

    actor Cache {
        private struct Entry {
            let checkRuns: [CheckRunSnapshot]
            let jobs: [ActionJobItem]
        }

        private let maximumEntryCount = 500
        private var entries: [RunKey: Entry] = [:]

        func jobs(for key: RunKey, checkRuns: [CheckRunSnapshot]) -> [ActionJobItem]? {
            guard let entry = entries[key], entry.checkRuns == checkRuns else {
                return nil
            }

            return entry.jobs
        }

        func store(_ jobs: [ActionJobItem], for key: RunKey, checkRuns: [CheckRunSnapshot]) {
            if entries.count >= maximumEntryCount, entries[key] == nil {
                entries.removeAll(keepingCapacity: true)
            }

            entries[key] = Entry(checkRuns: checkRuns, jobs: jobs)
        }
    }
}
