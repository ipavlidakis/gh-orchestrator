import GitHubCoreModels
import Foundation

struct ActionsJobsEnrichmentService: Sendable {
    private let jobsCaches = CredentialCache<ActionsEnrichmentJobLoader.Cache>()

    func discardReads(before generation: UInt64) async {
        await jobsCaches.discard(before: generation)
    }

    func enrichPullRequests(
        from snapshots: [RepositoryPullRequestSnapshot],
        client: URLSessionGitHubAPIClient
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
            let pinned = try await client.pinCredentials()
            let cache = await jobsCaches.value(for: pinned.generation) { ActionsEnrichmentJobLoader.Cache() }
            let loader = ActionsEnrichmentJobLoader(client: pinned.client)
            fetchedJobs = try await BoundedConcurrency().map(fetchTargets) { target in
                try await loader.load(
                    repository: target.repository,
                    runKey: target.runKey,
                    checkRuns: target.reference.checkRuns,
                    cache: cache
                )
            }
            try await pinned.client.checkPinnedRead()
        }
        var jobsByRunKey: [ActionsEnrichmentJobLoader.RunKey: [ActionJobItem]] = [:]
        for (target, jobs) in zip(fetchTargets, fetchedJobs) {
            jobsByRunKey[target.runKey] = jobs
        }

        return zip(pullRequests, referencesByPullRequest).map { snapshot, references in
            let details = checkDetails(
                checkRuns: snapshot.checkRuns, statusContexts: snapshot.statusContexts, references: references
            ) { reference in
                jobsByRunKey[ActionsEnrichmentJobLoader.RunKey(repository: snapshot.repository, runID: reference.id)] ?? []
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
                externalChecks: details.externalChecks,
                workflowRuns: details.workflowRuns
            )
        }
    }

    func dashboardCheckDetails(
        repository: GitHubRepository,
        checkRuns: [CheckRunSnapshot],
        statusContexts: [StatusContextSnapshot],
        workflowMetadata: [Int: ActionsWorkflowRunsResponseDTO.WorkflowRunDTO],
        client: URLSessionGitHubAPIClient
    ) async throws -> DashboardCheckDetails {
        let references = deduplicatedWorkflowRunReferences(from: checkRuns)
        let jobs = try await BoundedConcurrency().map(references) { reference in
            try await ActionsEnrichmentJobLoader(client: client).fetchJobs(repository: repository, runID: reference.id)
        }
        let jobsByRunID = Dictionary(uniqueKeysWithValues: zip(references.map(\.id), jobs))
        return checkDetails(
            checkRuns: checkRuns, statusContexts: statusContexts, references: references,
            workflowMetadata: workflowMetadata, dashboardRepository: repository
        ) { jobsByRunID[$0.id] ?? [] }
    }

    private func checkDetails(
        checkRuns: [CheckRunSnapshot],
        statusContexts: [StatusContextSnapshot],
        references: [WorkflowRunReference],
        workflowMetadata: [Int: ActionsWorkflowRunsResponseDTO.WorkflowRunDTO] = [:],
        dashboardRepository: GitHubRepository? = nil,
        jobsForRun: (WorkflowRunReference) -> [ActionJobItem]
    ) -> DashboardCheckDetails {
        let runs = references.map { reference in
            let jobs = jobsForRun(reference)
            let state = workflowState(jobs: jobs, reference: reference)
            let metadata = workflowMetadata[reference.id]
            // Either source reporting a running job keeps the rerun action disabled.
            let reportedStatus = metadata?.status?.lowercased()
            let status = state.status.lowercased() == "completed" ? (reportedStatus ?? state.status) : state.status
            return WorkflowRunItem(
                id: reference.id,
                name: metadata?.name ?? reference.workflowName ?? reference.checkName,
                status: status,
                conclusion: metadata == nil ? state.conclusion : (status == "completed" ? (metadata?.conclusion ?? state.conclusion) : nil),
                detailsURL: metadata?.htmlURL ?? reference.url ?? reference.fallbackDetailsURL,
                jobs: jobs
            )
        }
        return DashboardCheckDetails(
            workflowRuns: runs,
            externalChecks: externalChecks(
                checkRuns: checkRuns, statusContexts: statusContexts,
                dashboardRepository: dashboardRepository
            )
        )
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

    private func externalChecks(
        checkRuns: [CheckRunSnapshot],
        statusContexts: [StatusContextSnapshot],
        dashboardRepository: GitHubRepository?
    ) -> [ExternalCheckItem] {
        let externalCheckRuns = checkRuns.compactMap { checkRun -> ExternalCheckItem? in
            guard !isActionsBacked(checkRun) || (dashboardRepository != nil && checkRun.workflowRun == nil) else {
                return nil
            }

            let target = dashboardRepository.flatMap { repository -> ActionsCheckTarget? in
                guard checkRun.appSlug == "github-actions", let url = checkRun.detailsURL else { return nil }
                return ActionsCheckTarget(actionsJobURL: url, repository: repository)
            }
            return ExternalCheckItem(
                name: checkRun.name,
                status: checkRun.status,
                conclusion: checkRun.conclusion,
                detailsURL: checkRun.detailsURL,
                summary: checkRun.appName,
                actionsTarget: target
            )
        }

        let statusContextChecks = statusContexts.map { statusContext in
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
