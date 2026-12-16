import GitHubCoreModels
import Foundation

extension GitHubClient {
    /// Resolves an Actions job or workflow selected on a displayed pull request head.
    ///
    /// Supply the stamped revision returned by the dashboard or viewer check read.
    /// This operation loads metadata and permissions. Call `loadActionsJobLog(for:)` separately.
    public func loadActionsCheckDetails(
        for revision: DashboardPullRequestRevision, target: ActionsCheckTarget
    ) async throws -> ActionsCheckDetails {
        let (client, head) = try await dashboardDetailClient(for: revision)
        let path = "/repos/\(revision.address.repository.fullName)/actions"
        let job: Job?
        let runID: Int
        switch target {
        case .job(let id, let expectedRunID):
            guard id > 0 else { throw ActionsCheckError.unsupportedCheck }
            let result: Job = try await client.get("\(path)/jobs/\(id)", operation: "actionsCheckJob")
            guard result.id == id, result.runID > 0, expectedRunID == nil || result.runID == expectedRunID,
                  result.headSHA.lowercased() == head else { throw ActionsCheckError.unsupportedCheck }
            job = result
            runID = result.runID
        case .run(let id):
            job = nil
            runID = id
        }

        guard runID > 0 else { throw ActionsCheckError.unsupportedCheck }
        let run: Run = try await client.get("\(path)/runs/\(runID)", operation: "actionsCheckRun")
        guard run.id == runID, run.headSHA.lowercased() == head, run.attempt > 0,
              job?.attempt.map({ (1...run.attempt).contains($0) }) != false else {
            throw ActionsCheckError.unsupportedCheck
        }
        let access = try await actionsCheckAccess(revision, head: head, client: client)
        try await client.checkCurrentCredentialSession()

        return ActionsCheckDetails(
            presentation: .init(
                runID: run.id, runAttempt: run.attempt, runStatus: run.status, runConclusion: run.conclusion,
                runURL: run.url, jobID: job?.id, jobAttempt: job?.attempt, jobStatus: job?.status,
                jobConclusion: job?.conclusion, jobURL: job?.url, viewerCanRetry: access.canWrite,
                retryLimitReached: run.retryLimitReached(asOf: now())
            ),
            revision: revision
        )
    }

    /// Returns an uncached in-memory preview of the verified job's log.
    ///
    /// Retains up to 64 KiB of decoded response bytes, stops streaming above that cap,
    /// and displays up to 400 lines. The job keeps its original job ID across workflow attempts.
    /// Throws a sanitized `ActionsCheckError` on unavailable logs and propagates cancellation.
    public func loadActionsJobLog(for details: ActionsCheckDetails) async throws -> ActionsJobLog {
        guard details.canReadJobLog, let jobID = details.jobID else { throw ActionsCheckError.logUnavailable }
        guard let revision = details.revision else { throw DashboardDetailError.changedSession }
        let (client, _) = try await dashboardDetailClient(for: revision)
        return try await client.readActionsJobLog(repository: revision.address.repository, jobID: jobID)
    }

    /// Asks GitHub to rerun failed jobs in the displayed workflow attempt.
    ///
    /// Rechecks the head, account, permission, and current run immediately before one POST.
    /// An unconfirmed write is never replayed. A confirmed write evicts only affected check reads.
    public func rerunFailedActionsJobs(for details: ActionsCheckDetails) async throws {
        guard details.isFailedRun else { throw ActionsCheckError.runChanged }
        guard !details.retryLimitReached else { throw ActionsCheckError.retryLimitReached }
        guard details.viewerCanRetry else { throw ActionsCheckError.retryNotPermitted }
        guard let revision = details.revision else { throw DashboardDetailError.changedSession }
        let repository = revision.address.repository
        let (client, head) = try await dashboardDetailClient(for: revision)
        try await actionsRetries.perform(.init(
            generation: revision.generation, repository: repository.normalizedLookupKey,
            runID: details.runID, jobID: nil, runAttempt: details.runAttempt
        )) {
            try await requireActionsRetryAccess(revision, head: head, client: client)
            let path = "/repos/\(repository.fullName)/actions/runs/\(details.runID)"
            let run: Run = try await client.readCurrentActionsRun(path)
            guard run.id == details.runID, run.attempt == details.runAttempt,
                  run.headSHA.lowercased() == head, run.status == "completed", run.conclusion == "failure" else {
                throw ActionsCheckError.runChanged
            }
            guard !run.retryLimitReached(asOf: now()) else { throw ActionsCheckError.retryLimitReached }
            try await client.rerunFailedActionsJobs(path)
            await invalidateActionCheckReads(client: client, revision: revision, head: head, runID: run.id)
        }
    }

    /// Requests one rerun of a completed job from the displayed PR's current workflow attempt.
    ///
    /// Supply the run and job IDs from expanded checks. The job must belong to the current
    /// attempt, and the PR head and repository write permission must still match. Errors
    /// propagate without replaying the POST. Acceptance invalidates the affected check reads.
    public func rerunDashboardWorkflowJob(
        for revision: DashboardPullRequestRevision, runID: Int, jobID: Int
    ) async throws {
        let (client, head) = try await dashboardDetailClient(for: revision)
        guard runID > 0, jobID > 0 else { throw ActionsCheckError.unsupportedCheck }
        let repository = revision.address.repository
        try await actionsRetries.perform(.init(
            generation: revision.generation, repository: repository.normalizedLookupKey,
            runID: runID, jobID: jobID, runAttempt: nil
        )) {
            let path = "/repos/\(repository.fullName)/actions/runs/\(runID)"
            let run: Run = try await client.get(path, operation: "actionsCheckRun")
            guard run.id == runID, run.headSHA.lowercased() == head, run.attempt > 0,
                  run.status == "completed" else { throw ActionsCheckError.runChanged }
            guard !run.retryLimitReached(asOf: now()) else { throw ActionsCheckError.retryLimitReached }

            // The individual job response can omit its attempt. Use the attempt's job listing.
            let jobs = try await WorkflowRunJobs(client: client).load(repository: repository, runID: runID, attempt: run.attempt)
            guard jobs.contains(where: { $0.id == jobID && $0.status == "completed" }) else {
                throw ActionsCheckError.runChanged
            }
            try await requireActionsRetryAccess(revision, head: head, client: client)
            let current: Run = try await client.readCurrentActionsRun(path)
            guard current.id == run.id, current.headSHA.lowercased() == head, current.attempt == run.attempt,
                  current.status == "completed" else { throw ActionsCheckError.runChanged }
            try await rerunWorkflowJob(using: client, repository: repository, jobID: jobID)
            await invalidateActionCheckReads(client: client, revision: revision, head: head, runID: runID)
        }
    }

    /// Checks the current run after a job retry returns an uncertain result.
    ///
    /// The supplied listing reference must still belong to this client and session.
    /// The uncached read verifies run identity and head. A changed attempt alone
    /// cannot attribute a rerun to a particular command.
    public func checkActionsRetryRun(for reference: DashboardRevisionReference, runID: Int) async throws {
        try await checkActionsRetryRun(for: resolve(reference), runID: runID)
    }

    /// Checks the current run after a failed-jobs retry returns an uncertain result.
    ///
    /// Supply the original diagnostics from this client. The read stays within
    /// that authenticated session, repository, run, and head.
    public func checkActionsRetryRun(for details: ActionsCheckDetails) async throws {
        guard let revision = details.revision else { throw DashboardDetailError.changedSession }
        try await checkActionsRetryRun(for: revision, runID: details.runID)
    }

    private func checkActionsRetryRun(for revision: DashboardPullRequestRevision, runID: Int) async throws {
        guard runID > 0 else { throw ActionsCheckError.unsupportedCheck }
        let (client, head) = try await dashboardDetailClient(for: revision)
        let path = "/repos/\(revision.address.repository.fullName)/actions/runs/\(runID)"
        let run: Run = try await client.readCurrentActionsRun(path)
        guard run.id == runID, run.headSHA.lowercased() == head else { throw ActionsCheckError.runChanged }
        try await client.checkCurrentCredentialSession()
    }

    private func requireActionsRetryAccess(
        _ revision: DashboardPullRequestRevision, head: String, client: URLSessionGitHubAPIClient
    ) async throws {
        let access = try await actionsCheckAccess(revision, head: head, client: client, operation: "confirmActionsRetryAccess")
        guard access.canWrite else { throw ActionsCheckError.retryNotPermitted }
    }

    private func actionsCheckAccess(
        _ revision: DashboardPullRequestRevision, head: String, client: URLSessionGitHubAPIClient,
        operation: String = "actionsCheckAccess"
    ) async throws -> Access {
        let query = PullRequestDetailQuery(
            address: revision.address, after: nil, fields: "headRefOid repository { viewerPermission }"
        )
        guard let access: Access = try await query.fetch(using: client, operation: operation),
              access.headRefOid?.lowercased() == head else { throw DashboardDetailError.changedHead }
        return access
    }

    private struct Access: Decodable {
        let headRefOid: String?
        let repository: Repository?

        var canWrite: Bool {
            guard let permission = repository?.viewerPermission else { return false }
            return ["WRITE", "MAINTAIN", "ADMIN"].contains(permission)
        }

        struct Repository: Decodable { let viewerPermission: String? }
    }

    private struct Run: Decodable {
        let id: Int
        let attempt: Int
        let createdAt: Date
        let headSHA: String
        let status: String
        let conclusion: String?
        let url: URL?

        func retryLimitReached(asOf date: Date) -> Bool {
            // Attempt 1 is the initial run. GitHub allows up to 50 additional attempts in 30 days.
            attempt > 50 || date.timeIntervalSince(createdAt) > 30 * 24 * 60 * 60
        }

        enum CodingKeys: String, CodingKey {
            case id, status, conclusion
            case attempt = "run_attempt"
            case createdAt = "created_at"
            case headSHA = "head_sha"
            case url = "html_url"
        }
    }

    private struct Job: Decodable {
        let id: Int
        let runID: Int
        let attempt: Int?
        let headSHA: String
        let status: String
        let conclusion: String?
        let url: URL?

        enum CodingKeys: String, CodingKey {
            case id, status, conclusion
            case runID = "run_id"
            case attempt = "run_attempt"
            case headSHA = "head_sha"
            case url = "html_url"
        }
    }
}
