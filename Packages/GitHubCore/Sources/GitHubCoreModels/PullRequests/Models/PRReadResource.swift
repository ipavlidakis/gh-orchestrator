/// Read resources that can become stale independently for a pull request.
public enum PRReadResource: Codable, Hashable, Sendable {
    case summary, activity, threads, checks, fileCatalog, filePatches, listing
    case fileCatalogPage(after: String?)
    case replies(threadID: String)

    package var operation: String {
        switch self {
        case .summary: "pullRequestSummary"
        case .activity: "pullRequestActivity"
        case .threads: "pullRequestReviewThreads"
        case .checks: "pullRequestChecks"
        case .fileCatalog, .fileCatalogPage: "pullRequestDiffCatalog"
        case .filePatches: "pullRequestDiffPatches"
        case .listing: "pullRequestSearch"
        case .replies: "reviewThreadReplies"
        }
    }
}
