import Foundation

/// Combines pull request snapshots with the jobs of their GitHub Actions workflow runs.
public struct ActionsJobsEnrichmentService: Sendable {
    private let client: URLSessionGitHubAPIClient
    private let jobsCaches = CredentialCache<ActionsEnrichmentJobLoader.Cache>()

    init(client: URLSessionGitHubAPIClient) {
        self.client = client
    }

    /// Returns enriched pull requests in snapshot order.
    ///
    /// Each workflow run's jobs are loaded once per call. Completed job lists may be reused while
    /// their check snapshots and credential session still match. Throws if a required job list
    /// cannot be loaded. Task cancellation propagates.
    public func buildPullRequestItems(
        from snapshots: [RepositoryPullRequestSnapshot]
    ) async throws -> [PullRequestItem] {
        let pullRequests = snapshots.flatMap(\.pullRequests)
        let referencesByPullRequest = pullRequests.map { deduplicatedWorkflowRunReferences(from: $0.checkRuns) }

        // Fetch every run's jobs once, with bounded fan-out across all pull requests.
        var fetchTargets: [JobsFetchTarget] = []
        var seenKeys = Set<ActionsEnrichmentJobLoader.RunKey>()
        for (snapshot, references) in zip(pullRequests, referencesByPullRequest) {
            for reference in references {
                let target = JobsFetchTarget(repository: snapshot.repository, reference: reference)
                if seenKeys.insert(target.runKey).inserted {
                    fetchTargets.append(target)
                }
            }
        }

        var fetchedJobs: [[ActionJobItem]] = []
        if !fetchTargets.isEmpty {
            let pinned = try client.pinCredentials()
            let cache = await jobsCaches.value(for: pinned.session) { ActionsEnrichmentJobLoader.Cache() }
            let loader = ActionsEnrichmentJobLoader(client: pinned.client, cache: cache)
            fetchedJobs = try await BoundedConcurrency().map(fetchTargets) { target in
                try await loader.load(
                    repository: target.repository,
                    runKey: target.runKey,
                    checkRuns: target.reference.checkRuns
                )
            }
        }
        var jobsByRunKey: [ActionsEnrichmentJobLoader.RunKey: [ActionJobItem]] = [:]
        for (target, jobs) in zip(fetchTargets, fetchedJobs) {
            jobsByRunKey[target.runKey] = jobs
        }

        return zip(pullRequests, referencesByPullRequest).map { snapshot, references in
            let workflowRuns = references.map { reference in
                let jobs = jobsByRunKey[ActionsEnrichmentJobLoader.RunKey(repository: snapshot.repository, runID: reference.id)] ?? []
                let state = workflowState(jobs: jobs, reference: reference)
                return WorkflowRunItem(
                    id: reference.id,
                    name: reference.workflowName ?? reference.checkName,
                    status: state.status,
                    conclusion: state.conclusion,
                    detailsURL: reference.url ?? reference.fallbackDetailsURL,
                    jobs: jobs
                )
            }

            return PullRequestItem(
                repository: snapshot.repository,
                number: snapshot.number,
                title: snapshot.title,
                url: snapshot.url,
                authorLogin: snapshot.authorLogin,
                isDraft: snapshot.isDraft,
                createdAt: snapshot.createdAt,
                updatedAt: snapshot.updatedAt,
                reviewStatus: snapshot.reviewStatus,
                mergeable: snapshot.mergeable,
                unresolvedReviewThreadCount: snapshot.unresolvedReviewThreadCount,
                unresolvedReviewComments: snapshot.unresolvedReviewComments.map { comment in
                    UnresolvedReviewCommentItem(
                        url: comment.url,
                        authorLogin: comment.authorLogin,
                        bodyText: comment.bodyText,
                        filePath: comment.filePath,
                        authorAvatarURL: comment.authorAvatarURL,
                        createdAt: comment.createdAt
                    )
                },
                checkRollupState: snapshot.checkRollupState,
                externalChecks: externalChecks(for: snapshot),
                workflowRuns: workflowRuns
            )
        }
    }

    private func workflowState(
        jobs: [ActionJobItem],
        reference: WorkflowRunReference
    ) -> (status: String, conclusion: String?) {
        guard !jobs.isEmpty else {
            return (reference.status, reference.conclusion)
        }
        if jobs.contains(where: { $0.status.caseInsensitiveCompare("in_progress") == .orderedSame }) {
            return ("in_progress", nil)
        }
        if let pending = jobs.first(where: { $0.status.caseInsensitiveCompare("completed") != .orderedSame }) {
            return (pending.status, nil)
        }
        let conclusions = jobs.compactMap { $0.conclusion?.lowercased() }
        let failure = conclusions.first { !["success", "skipped", "neutral"].contains($0) }
        return ("completed", failure ?? (conclusions.contains("success") ? "success" : conclusions.first))
    }

    private func externalChecks(for snapshot: PullRequestSnapshotItem) -> [ExternalCheckItem] {
        let externalCheckRuns = snapshot.checkRuns.compactMap { checkRun -> ExternalCheckItem? in
            guard !isActionsBacked(checkRun) else {
                return nil
            }

            return ExternalCheckItem(
                name: checkRun.name,
                status: checkRun.status,
                conclusion: checkRun.conclusion,
                detailsURL: checkRun.detailsURL,
                summary: checkRun.appName
            )
        }

        let statusContextChecks = snapshot.statusContexts.map { statusContext in
            ExternalCheckItem(
                name: statusContext.context,
                status: statusContext.state,
                conclusion: nil,
                detailsURL: statusContext.targetURL,
                summary: statusContext.description
            )
        }

        return externalCheckRuns + statusContextChecks
    }

    private func deduplicatedWorkflowRunReferences(
        from checkRuns: [CheckRunSnapshot]
    ) -> [WorkflowRunReference] {
        var orderedReferences: [WorkflowRunReference] = []
        var seenRunIDs = Set<Int>()
        let checksByRunID = Dictionary(grouping: checkRuns.filter(isActionsBacked)) { $0.workflowRun?.id }

        for checkRun in checkRuns where isActionsBacked(checkRun) {
            guard let workflowRun = checkRun.workflowRun else {
                continue
            }

            guard seenRunIDs.insert(workflowRun.id).inserted else {
                continue
            }

            orderedReferences.append(
                WorkflowRunReference(
                    id: workflowRun.id,
                    url: workflowRun.url,
                    workflowName: workflowRun.workflowName,
                    checkName: checkRun.name,
                    status: checkRun.status,
                    conclusion: checkRun.conclusion,
                    checkRuns: checksByRunID[workflowRun.id] ?? [],
                    fallbackDetailsURL: checkRun.detailsURL
                )
            )
        }

        return orderedReferences
    }

    private func isActionsBacked(_ checkRun: CheckRunSnapshot) -> Bool {
        checkRun.appSlug == "github-actions" || checkRun.workflowRun != nil
    }

    private struct WorkflowRunReference: Equatable, Sendable {
        let id: Int
        let url: URL?
        let workflowName: String?
        let checkName: String
        let status: String
        let conclusion: String?
        let checkRuns: [CheckRunSnapshot]
        let fallbackDetailsURL: URL?
    }

    private struct JobsFetchTarget: Sendable {
        let repository: GitHubRepository
        let reference: WorkflowRunReference

        var runKey: ActionsEnrichmentJobLoader.RunKey {
            ActionsEnrichmentJobLoader.RunKey(repository: repository, runID: reference.id)
        }
    }
}
