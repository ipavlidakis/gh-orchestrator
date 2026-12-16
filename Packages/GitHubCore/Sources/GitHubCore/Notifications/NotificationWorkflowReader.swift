import GitHubCoreModels
import Foundation

struct NotificationWorkflowReader {
    let api: URLSessionGitHubAPIClient
    let request: NotificationRepositoryRequest
    private var reads: [Reference: RunRead] = [:]

    init(api: URLSessionGitHubAPIClient, request: NotificationRepositoryRequest) {
        self.api = api
        self.request = request
    }

    mutating func load(_ references: [Reference]) async throws -> Result {
        var result = Result()
        for reference in references where matchesWorkflow(reference) {
            let read: RunRead
            if let existing = reads[reference] {
                read = existing
            } else {
                read = try await loadRun(reference)
                reads[reference] = read
            }
            guard let run = read.run else {
                result.runsComplete = false
                result.jobsComplete = false
                continue
            }
            result.attempts[run.id] = run.attempt
            result.jobsComplete = result.jobsComplete && read.jobs != nil
            result.runs.append(WorkflowRunItem(
                id: run.id, name: reference.workflowName, status: run.status, conclusion: run.conclusion,
                detailsURL: run.htmlURL, jobs: read.jobs ?? []
            ))
        }
        return result
    }

    private func matchesWorkflow(_ reference: Reference) -> Bool {
        let name = reference.normalizedName
        return !name.isEmpty && (request.workflowNames.isEmpty || request.workflowNames.contains(name))
    }

    private func loadRun(_ reference: Reference) async throws -> RunRead {
        let run: Run
        do {
            run = try await api.get(reference.apiPath, operation: "notificationWorkflowRun")
            guard run.id == reference.id, run.attempt > 0, !run.status.isEmpty else { throw incompleteNotificationRead() }
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            return RunRead(run: nil, jobs: nil)
        }

        guard request.signals.contains(.workflowJobs) else { return RunRead(run: run, jobs: []) }
        do {
            let filters = request.jobNamesByWorkflow[reference.normalizedName] ?? []
            let jobs = try await WorkflowRunJobs(client: api).load(
                repository: reference.repository, runID: run.id, attempt: run.attempt
            )
            let matching = jobs.compactMap { job -> ActionJobItem? in
                let name = job.name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                guard !name.isEmpty, filters.isEmpty || filters.contains(name) else { return nil }
                return ActionJobItem(
                    id: job.id, name: job.name, status: job.status, conclusion: job.conclusion, detailsURL: job.htmlURL
                )
            }
            return RunRead(run: run, jobs: matching)
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            return RunRead(run: run, jobs: nil)
        }
    }

    struct Reference: Hashable {
        let repository: GitHubRepository
        let id: Int
        let workflowName: String

        var normalizedName: String {
            workflowName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        }

        var apiPath: String { "/repos/\(repository.fullName)/actions/runs/\(id)" }

        init(resourcePath: String, workflowName: String) throws {
            let parts = resourcePath.split(separator: "/")
            guard parts.count == 5, parts[2] == "actions", parts[3] == "runs",
                  let id = Int(parts[4]), id > 0,
                  let repository = GitHubRepository(owner: String(parts[0]), name: String(parts[1])) else {
                throw incompleteNotificationRead()
            }
            self.repository = repository
            self.id = id
            self.workflowName = workflowName
        }
    }

    struct Result {
        var runs: [WorkflowRunItem] = []
        var attempts: [Int: Int] = [:]
        var runsComplete = true
        var jobsComplete = true
    }

    private struct RunRead {
        let run: Run?
        let jobs: [ActionJobItem]?
    }

    private struct Run: Decodable {
        let id: Int
        let attempt: Int
        let status: String
        let conclusion: String?
        let htmlURL: URL?

        enum CodingKeys: String, CodingKey {
            case id, status, conclusion
            case attempt = "run_attempt"
            case htmlURL = "html_url"
        }
    }
}
