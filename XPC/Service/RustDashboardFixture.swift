#if RUST_DASHBOARD_FIXTURE
import Foundation
@_spi(DashboardInterop) import GitHubCore

/// The signed offline lane uses the same pinned host read as the parity runner.
enum RustDashboardFixture {
    static func load(_ client: GitHubClient, _ request: DashboardListingRequest) async throws -> DashboardListing {
        try Task.checkCancellation()
        guard let state = gh_rust_dashboard_listing_create() else { throw Failure.unavailable }
        defer { gh_rust_dashboard_listing_destroy(state) }
        do {
            return try await client.loadDashboard(request) { page in
                try Task.checkCancellation()
                return try project(page, state: state)
            }
        } catch PullRequestSnapshotServiceError.requestFailed(_, .some(.rateLimited(let limit))) {
            throw GitHubAPIClientError.rateLimited(limit)
        }
    }

    private static func project(
        _ page: DashboardSearchPage, state: OpaquePointer
    ) throws -> (rows: [DashboardSearchPage.Selection], continuePaging: Bool) {
        guard page.rows.count <= 100 else { throw Failure.bounds }
        var text = TextArena()
        let rows = try page.rows.map { row in
            GHDashboardInputRow(
                number: Int64(row.number ?? 0),
                repository_key: try text.append(row.repositoryKey),
                head: try text.append(row.head),
                commit_oid: try text.append(row.commitOID),
                rollup_state: try text.append(row.rollupState),
                review_decision: try text.append(row.reviewDecision),
                mergeable: try text.append(row.mergeable),
                is_null: flag(row.isNull),
                is_pull_request: flag(row.isPullRequest),
                is_forbidden: flag(row.isForbidden),
                is_head_withheld: flag(row.isHeadWithheld),
                are_checks_withheld: flag(row.areChecksWithheld),
                has_required_fields: flag(row.hasRequiredFields && row.number != nil),
                rollup_is_absent: flag(row.rollupIsAbsent)
            )
        }
        let cursor = try text.append(page.endCursor)
        var selections = [GHDashboardSelection](repeating: GHDashboardSelection(), count: rows.count)
        let status = rows.withUnsafeBufferPointer { rows in
            text.bytes.withUnsafeBufferPointer { bytes in
                selections.withUnsafeMutableBufferPointer { output in
                    var input = GHDashboardPage(
                        issue_count: Int64(page.issueCount), rows: rows.baseAddress, count: rows.count,
                        text: bytes.baseAddress, text_count: bytes.count, cursor: cursor,
                        has_next_page: flag(page.hasNextPage), has_out_of_bounds_denial: flag(page.hasOutOfBoundsDenial)
                    )
                    return gh_rust_dashboard_listing_page(state, &input, output.baseAddress)
                }
            }
        }
        switch status {
        case GH_DASHBOARD_DONE, GH_DASHBOARD_NEXT:
            let selected = try selections.enumerated().compactMap { index, selection in
                try decode(selection, at: index)
            }
            return (selected, status == GH_DASHBOARD_NEXT)
        case GH_DASHBOARD_PANICKED:
            throw Failure.unavailable
        case GH_DASHBOARD_SEARCH_CAP:
            throw PullRequestSnapshotServiceError.requestFailed(
                message: "This category exceeds GitHub's 1,000-result search limit (\(page.issueCount) matches)."
            )
        case GH_DASHBOARD_DENIED_ROW:
            throw invalid("GitHub reported access errors for unexpected search rows.")
        case GH_DASHBOARD_NULL_ROW:
            throw invalid("GitHub returned an empty search row without an access error.")
        case GH_DASHBOARD_REPOSITORY:
            throw invalid("Missing or invalid repository in GraphQL pull request response")
        case GH_DASHBOARD_REQUIRED_FIELDS:
            throw invalid("Missing required pull request fields in GraphQL response")
        case GH_DASHBOARD_NUMBER:
            throw invalid("Invalid pull request number in dashboard row.")
        case GH_DASHBOARD_CURSOR:
            throw invalid("Missing or repeated search pagination cursor")
        case GH_DASHBOARD_BOUNDS:
            throw Failure.bounds
        default:
            throw Failure.unavailable
        }
    }

    private static func decode(
        _ selection: GHDashboardSelection, at index: Int
    ) throws -> DashboardSearchPage.Selection? {
        guard selection.include <= 1, selection.retain_head <= 1 else { throw Failure.unavailable }
        guard selection.include == 1 else { return nil }
        let review: ReviewStatus
        switch selection.review {
        case GH_DASHBOARD_REVIEW_NONE: review = .none
        case GH_DASHBOARD_REVIEW_REQUIRED: review = .reviewRequired
        case GH_DASHBOARD_APPROVED: review = .approved
        case GH_DASHBOARD_CHANGES_REQUESTED: review = .changesRequested
        default: throw Failure.unavailable
        }
        let mergeable: MergeableState
        switch selection.mergeable {
        case GH_DASHBOARD_MERGE_UNKNOWN: mergeable = .unknown
        case GH_DASHBOARD_MERGEABLE: mergeable = .mergeable
        case GH_DASHBOARD_CONFLICTING: mergeable = .conflicting
        default: throw Failure.unavailable
        }
        let checks: CheckRollupState
        switch selection.checks {
        case GH_DASHBOARD_CHECK_NONE: checks = .none
        case GH_DASHBOARD_CHECK_UNAVAILABLE: checks = .unavailable
        case GH_DASHBOARD_CHECK_PENDING: checks = .pending
        case GH_DASHBOARD_CHECK_PASSING: checks = .passing
        case GH_DASHBOARD_CHECK_FAILING: checks = .failing
        default: throw Failure.unavailable
        }
        return .init(index: index, retainHead: selection.retain_head == 1, review: review, mergeable: mergeable, checks: checks)
    }

    private static func invalid(_ message: String) -> PullRequestSnapshotServiceError {
        .invalidResponse(message: message)
    }

    private static func flag(_ value: Bool) -> UInt8 { value ? 1 : 0 }

    private enum Failure: Error {
        case bounds, unavailable
    }

    private struct TextArena {
        var bytes: [UInt8] = []

        mutating func append(_ value: String?) throws -> GHDashboardText {
            guard let value else { return GHDashboardText() }
            let utf8 = value.utf8
            guard utf8.count <= (1 << 20) - bytes.count else { throw Failure.bounds }
            let view = GHDashboardText(offset: UInt32(bytes.count), length: UInt32(utf8.count))
            bytes.append(contentsOf: utf8)
            return view
        }
    }
}
#endif
