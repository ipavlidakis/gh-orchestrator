import Foundation

extension GitHubClient {
    /// Reads checks for a listed dashboard revision and loads jobs for its Actions runs.
    ///
    /// Revalidates bounded REST representations using the client's read policy. If the
    /// representations are unavailable, it requests a bounded page of GraphQL contexts.
    /// Throws if GitHub or the credential session no longer matches the listed head.
    public func loadDashboardChecks(
        for revision: DashboardPullRequestRevision,
        verdict: CheckRollupState,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardCheckDetails {
        let (client, head) = try await dashboardDetailClient(for: revision)
        let address = revision.address
        let rest = try await DashboardRESTCheckRead(
            client: client, address: address, head: head, limit: queryLimits.checkContextLimit
        ).load()
        let contexts: DashboardRESTCheckRead.Contexts
        if let rest, !rest.isEmpty || verdict == .none {
            contexts = rest
        } else {
            let result: GraphQLChecks = try await dashboardDetail(
                for: address, client: client, operation: "dashboardChecksFallback",
                fields: "headRefOid statusCheckRollup { \(queryLimits.checkContextsFields) }"
            )
            try requireDashboardHead(result.headRefOid, matches: head)
            contexts = DashboardRESTCheckRead.Contexts(
                checkRuns: result.contexts?.checkRuns ?? [],
                statusContexts: result.contexts?.statusContexts ?? [],
                workflowMetadata: [:]
            )
        }

        let details = try await actionsJobsEnrichmentService.dashboardCheckDetails(
            repository: address.repository, checkRuns: contexts.checkRuns, statusContexts: contexts.statusContexts,
            workflowMetadata: contexts.workflowMetadata, client: client
        )
        let confirmation: DashboardHead = try await dashboardDetail(
            for: address, client: client, operation: "dashboardConfirmHead", fields: "headRefOid"
        )
        try requireDashboardHead(confirmation.headRefOid, matches: head)
        _ = try await dashboardDetailClient(for: revision)
        return details
    }

    /// Loads the bounded unresolved comment bodies for a listed dashboard revision.
    ///
    /// Uses the persisted thread and comment limits. Throws if the request, listed head,
    /// or credential session is no longer valid.
    public func loadDashboardReviewComments(
        for revision: DashboardPullRequestRevision,
        queryLimits: PullRequestSnapshotQueryLimits
    ) async throws -> DashboardReviewComments {
        let (client, head) = try await dashboardDetailClient(for: revision)
        let result: ReviewComments = try await dashboardDetail(
            for: revision.address, client: client, operation: "dashboardReviewComments",
            fields: "headRefOid \(queryLimits.reviewThreadsFields)"
        )
        try requireDashboardHead(result.headRefOid, matches: head)
        _ = try await dashboardDetailClient(for: revision)
        return result.reviewThreads.unresolvedComments
    }

    /// Requests a dashboard job rerun and evicts the affected REST representations.
    ///
    /// Supply the workflow run and job IDs from expanded checks for this revision.
    /// Other repositories, PR heads, and unrelated reads retain their cached responses.
    public func rerunDashboardWorkflowJob(
        for revision: DashboardPullRequestRevision,
        runID: Int,
        jobID: Int
    ) async throws {
        let (client, head) = try await dashboardDetailClient(for: revision)
        try await actionsRetries.perform(.init(
            generation: revision.generation, repository: revision.address.repository.normalizedLookupKey,
            runID: runID, jobID: jobID, runAttempt: nil
        )) {
            let confirmation: DashboardHead = try await dashboardDetail(
                for: revision.address, client: client, operation: "dashboardConfirmHead", fields: "headRefOid"
            )
            try requireDashboardHead(confirmation.headRefOid, matches: head)
            try await rerunWorkflowJob(using: client, repository: revision.address.repository, jobID: jobID)
            await invalidateActionCheckReads(client: client, revision: revision, head: head, runID: runID)
        }
    }

    func invalidateActionCheckReads(
        client: URLSessionGitHubAPIClient, revision: DashboardPullRequestRevision, head: String, runID: Int
    ) async {
        let repositoryPath = "/repos/\(revision.address.repository.normalizedLookupKey)"
        let commitPath = "\(repositoryPath)/commits/\(head)"
        let runPath = "\(repositoryPath)/actions/runs/\(runID)"
        await client.reads.invalidateAuthenticatedReads { key in
            guard key.scope.generation == revision.generation, let url = key.url else { return false }
            let path = url.path.lowercased()
            switch key.operation {
            case "pullRequestChecks", "dashboardChecksFallback":
                guard let body = key.body,
                      let request = try? JSONDecoder().decode(CheckReadRequest.self, from: body) else { return false }
                return request.variables.matches(revision.address)
            case "dashboardCheckRuns": return path.hasSuffix("\(commitPath)/check-runs")
            case "dashboardCommitStatuses": return path.hasSuffix("\(commitPath)/status")
            case "listWorkflowRunJobs": return path.hasSuffix("\(runPath)/jobs")
            case "actionsCheckRun": return path.hasSuffix(runPath)
            case "dashboardWorkflowRuns":
                return path.hasSuffix("\(repositoryPath)/actions/runs")
                    && url.query()?.split(separator: "&").contains("head_sha=\(head)") == true
            default: return false
            }
        }
    }

    func dashboardDetailClient(
        for revision: DashboardPullRequestRevision
    ) async throws -> (URLSessionGitHubAPIClient, String) {
        let pinned = try await api.pinCredentials()
        guard revision.readCoordinator == ObjectIdentifier(pinned.client.reads),
              revision.generation == pinned.generation else {
            throw DashboardDetailError.changedSession
        }
        try await pinned.client.checkPinnedRead()
        guard let head = revision.headOID else { throw DashboardDetailError.missingHead }
        return (pinned.client, head)
    }

    private func dashboardDetail<Response: Decodable>(
        for address: PullRequestAddress, client: URLSessionGitHubAPIClient, operation: String, fields: String
    ) async throws -> Response {
        let query = PullRequestDetailQuery(address: address, after: nil, fields: fields)
        guard let response: Response = try await query.fetch(using: client, operation: operation) else {
            throw missingPullRequest()
        }
        return response
    }

    private func requireDashboardHead(_ returnedHead: String?, matches head: String) throws {
        guard returnedHead?.lowercased() == head else {
            throw DashboardDetailError.changedHead
        }
    }

    private struct CheckReadRequest: Decodable {
        let variables: Variables

        struct Variables: Decodable {
            let owner: String
            let name: String
            let number: Int

            func matches(_ address: PullRequestAddress) -> Bool {
                number == address.number && "\(owner)/\(name)".lowercased() == address.repository.normalizedLookupKey
            }
        }
    }

    private struct DashboardHead: Decodable {
        let headRefOid: String?
    }

    private struct ReviewComments: Decodable {
        let headRefOid: String?
        let reviewThreads: PullRequestSearchResponseDTO.ReviewThreadConnectionDTO
    }

    private struct GraphQLChecks: Decodable {
        let headRefOid: String?
        let contexts: PullRequestSearchResponseDTO.CheckContextConnectionDTO?

        enum CodingKeys: String, CodingKey { case headRefOid, statusCheckRollup }

        init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            headRefOid = try values.decodeIfPresent(String.self, forKey: .headRefOid)
            contexts = try values.decodeIfPresent(PullRequestSearchResponseDTO.StatusCheckRollupDTO.self, forKey: .statusCheckRollup)?.contexts
            guard values.contains(.statusCheckRollup) else {
                throw GitHubAPIClientError.invalidResponse(message: "GitHub did not return the check details.")
            }
        }
    }
}
