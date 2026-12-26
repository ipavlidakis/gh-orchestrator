import Foundation
import GitHubCoreModels

struct BackendXPCViewerRead: Codable, Equatable, Sendable {
    let address: BackendXPCAddress
    let operation: Operation

    enum Operation: Codable, Equatable, Sendable {
        case summary
        case checks(after: String?)
        case activity(after: String?)
        case threads(after: String?)
        case replies(threadID: String, after: String?)
        case confirmComment(threadID: String?, confirmation: PRCommentConfirmation)
        case confirmLineComment(selection: PRDiffLineSelection, confirmation: PRCommentConfirmation)
        case confirmFileComment(path: String, confirmation: PRCommentConfirmation)
        case reviewers(query: String, after: String?)
        case files(after: String?)
        case patchPage(BackendXPCViewerPatchPage, offset: Int)
        case fileViewed(path: String, after: String?, expected: PRDiffRevision)
        case confirmReview(attempt: UUID)
        case lifecycleStatus
        case comment(PRCommentTarget)
        case invalidate(resources: Set<PRReadResource>)
    }

    func accepts(_ value: BackendXPCViewerReadResult) -> Bool {
        switch (operation, value) {
        case (.checks, .checks(let page)):
            guard let reference = page.actionsReference else { return true }
            return reference.address == address && reference.scope == .pullRequest(address) &&
                reference.head == page.headRefOid?.lowercased()
        case (.patchPage(let page, let offset), .patchPage(let chunk)):
            return chunk.isValid(for: page, offset: offset)
        case (.summary, .summary), (.activity, .activity), (.threads, .threads), (.replies, .replies),
             (.confirmComment, .confirmedComment), (.confirmLineComment, .confirmedComment), (.confirmFileComment, .confirmedComment),
             (.reviewers, .reviewers), (.files, .files), (.fileViewed, .fileViewed),
             (.confirmReview, .confirmedReview), (.lifecycleStatus, .lifecycleStatus), (.comment, .comment),
             (.invalidate, .invalidated):
            return true
        default:
            return false
        }
    }
}

enum BackendXPCViewerReadResult: Codable, Equatable, Sendable {
    case summary(PRSummary)
    case checks(BackendXPCViewerCheckPage)
    case activity(PRConnection<PRActivity>)
    case threads(PRConnection<PRThread>)
    case replies(PRConnection<PRComment>)
    case confirmedComment(PRComment?)
    case reviewers(PRConnection<PRReviewer>)
    case files(PRDiffSnapshot)
    case patchPage(BackendXPCViewerPatchChunk)
    case fileViewed(Bool)
    case confirmedReview(PRActivity?)
    case lifecycleStatus(PRLifecycleStatus)
    case comment(PRComment)
    case invalidated
}

extension BackendXPCAddress {
    init(viewerAddress: PullRequestAddress) {
        self.init(owner: viewerAddress.repository.owner, repository: viewerAddress.repository.name, number: viewerAddress.number)
    }

    var viewerAddress: PullRequestAddress? {
        guard let repository = GitHubRepository(owner: owner, name: repository) else { return nil }
        return PullRequestAddress(repository: repository, number: number)
    }
}
