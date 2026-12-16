import GitHubCoreModels
import Foundation

struct NotificationRepositoryReader {
    let client: GitHubClient
    let request: NotificationRepositoryRequest

    func load() async throws -> NotificationRepositorySnapshot {
        let listing: Listing
        do {
            listing = try await loadListingWithFallback()
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            return snapshot(coverage: error is RepositoryAccessDenied ? .denied : .partial)
        }

        var coverage = completeCoverage
        for signal in listing.incompleteSignals where coverage[signal] != nil {
            coverage[signal] = .partial
        }
        var items: [NotificationPullRequest] = []

        // Several PRs can share a head and run. Revalidate each run once per poll.
        var runs = NotificationWorkflowReader(api: client.api, request: request)
        for row in listing.rows {
            try Task.checkCancellation()
            var item = NotificationPullRequest(
                number: row.number, title: row.title, url: row.url,
                authorLogin: row.author?.login, reviewStatus: row.reviewStatus
            )

            if coverage[.unresolvedComments] == .complete {
                do {
                    item.unresolvedComments = try await readComments(row)
                } catch is CancellationError {
                    throw CancellationError()
                } catch {
                    coverage[.unresolvedComments] = .partial
                }
            }

            if request.readsActions, listing.incompleteSignals.isDisjoint(with: [.workflowRuns, .workflowJobs]) {
                do {
                    let references = try await readWorkflowReferences(row)
                    let result = try await runs.load(references)
                    item.workflowRuns = result.runs
                    item.workflowAttempts = result.attempts
                    if !result.runsComplete, coverage[.workflowRuns] != nil { coverage[.workflowRuns] = .partial }
                    if !result.jobsComplete, coverage[.workflowJobs] != nil { coverage[.workflowJobs] = .partial }
                } catch is CancellationError {
                    throw CancellationError()
                } catch {
                    if coverage[.workflowRuns] != nil { coverage[.workflowRuns] = .partial }
                    if coverage[.workflowJobs] != nil { coverage[.workflowJobs] = .partial }
                }
            }
            items.append(item)
        }

        return NotificationRepositorySnapshot(repository: request.repository, pullRequests: items, coverage: coverage)
    }

    private var completeCoverage: [NotificationSignal: NotificationRepositorySnapshot.Coverage] {
        Dictionary(uniqueKeysWithValues: request.signals.union([.pullRequests]).map { ($0, .complete) })
    }

    private func snapshot(coverage: NotificationRepositorySnapshot.Coverage) -> NotificationRepositorySnapshot {
        NotificationRepositorySnapshot(
            repository: request.repository, pullRequests: [], coverage: completeCoverage.mapValues { _ in coverage }
        )
    }

    private func loadListingWithFallback() async throws -> Listing {
        let readsComments = request.signals.contains(.unresolvedComments)
        do {
            return try await loadListing(comments: readsComments, actions: request.readsActions)
        } catch let error as GitHubAPIClientError {
            guard readsComments || request.readsActions else { throw error }
            switch error {
            case .invalidResponse, .graphQLRequestFailed:
                // A failed nested field can null out an entire PR row. Recover the roster and reviews
                // from the repository connection without treating any missing details as empty.
                let fallback = try await loadListing(comments: false, actions: false)
                guard !fallback.rows.isEmpty else { return fallback }
                let detailSignals: Set<NotificationSignal> = [.unresolvedComments, .workflowRuns, .workflowJobs]
                return Listing(
                    rows: fallback.rows,
                    incompleteSignals: fallback.incompleteSignals.union(request.signals.intersection(detailSignals))
                )
            default:
                throw error
            }
        }
    }

    private func loadListing(comments: Bool, actions: Bool) async throws -> Listing {
        let first = try await listingPage(after: nil, comments: comments, actions: actions)
        guard !first.isArchived else { return Listing(rows: [], incompleteSignals: []) }
        guard let pullRequests = first.pullRequests else { throw incompleteNotificationRead() }

        var incompleteSignals = first.incompleteSignals
        let rows = try await pullRequests.readAll(identifiedBy: \.number) { cursor in
            let page = try await listingPage(after: cursor, comments: comments, actions: actions)
            guard !page.isArchived, let pullRequests = page.pullRequests else { throw incompleteNotificationRead() }
            incompleteSignals.formUnion(page.incompleteSignals)
            return pullRequests
        }
        return Listing(rows: rows, incompleteSignals: incompleteSignals)
    }

    private func listingPage(after cursor: String?, comments: Bool, actions: Bool) async throws -> RepositoryPage {
        let pageSize = comments || actions ? 40 : 100
        let result: (data: ListingData, errors: [URLSessionGitHubAPIClient.GraphQLError])
        do {
            result = try await client.api.graphQL(operation: "notificationPullRequests", query: """
            query NotificationPullRequests($owner: String!, $name: String!, $cursor: String) {
              repository(owner: $owner, name: $name) {
                isArchived
                pullRequests(states: OPEN, orderBy: {field: CREATED_AT, direction: DESC}, first: \(pageSize), after: $cursor) {
                  totalCount pageInfo { hasNextPage endCursor }
                  nodes {
                    number title url author { login }
                    \(request.signals.contains(.reviews) ? "reviewDecision" : "")
                    \(comments ? threadFields(first: 10, after: nil) : "")
                    \(actions ? workflowFields(first: 15, after: nil) : "")
                  }
                }
              }
            }
            """, variables: ListingVariables(owner: request.repository.owner, name: request.repository.name, cursor: cursor),
            accepting: { $0.deniesNotificationRepository || $0.notificationSignal != nil })
        } catch let error as GitHubAPIClientError {
            if case .requestFailed(let status, _) = error, status == 403 || status == 404 {
                throw RepositoryAccessDenied()
            }
            throw error
        }

        if result.errors.contains(where: \.deniesNotificationRepository) { throw RepositoryAccessDenied() }
        guard let repository = result.data.repository else { throw incompleteNotificationRead() }
        var incompleteSignals = Set(result.errors.compactMap(\.notificationSignal))
        if incompleteSignals.contains(.workflowRuns) { incompleteSignals.insert(.workflowJobs) }
        return RepositoryPage(
            isArchived: repository.isArchived, pullRequests: repository.pullRequests, incompleteSignals: incompleteSignals
        )
    }

    private struct Listing {
        let rows: [Row]
        let incompleteSignals: Set<NotificationSignal>
    }

    private struct RepositoryPage {
        let isArchived: Bool
        let pullRequests: NotificationConnection<Row>?
        let incompleteSignals: Set<NotificationSignal>
    }

    private struct ListingData: Decodable {
        let repository: Repository?

        struct Repository: Decodable {
            let isArchived: Bool
            let pullRequests: NotificationConnection<Row>?
        }
    }

    private struct ListingVariables: Encodable {
        let owner: String
        let name: String
        let cursor: String?
    }

    private struct RepositoryAccessDenied: Error {}

    struct Row: Decodable {
        let number: Int
        let title: String
        let url: URL
        let author: Author?
        let reviewDecision: String?
        let reviewThreads: NotificationConnection<Thread>?
        let headRefOid: String?
        let commits: CommitNodes?

        var reviewStatus: ReviewStatus {
            switch reviewDecision {
            case "APPROVED": .approved
            case "CHANGES_REQUESTED": .changesRequested
            case "REVIEW_REQUIRED": .reviewRequired
            default: .none
            }
        }
    }

    struct Author: Decodable {
        let login: String
    }
}

private extension URLSessionGitHubAPIClient.GraphQLError {
    var deniesNotificationRepository: Bool {
        guard type == "FORBIDDEN" || type == "NOT_FOUND",
              let path, path.count == 1, case .field("repository") = path[0] else { return false }
        return true
    }

    var notificationSignal: NotificationSignal? {
        guard let path, path.count >= 5,
              case .field("repository") = path[0],
              case .field("pullRequests") = path[1],
              case .field("nodes") = path[2], case .index = path[3] else { return nil }
        switch path[4] {
        case .field("reviewDecision"): return .reviews
        case .field("reviewThreads"): return .unresolvedComments
        case .field("commits"), .field("headRefOid"): return .workflowRuns
        default: return nil
        }
    }
}
