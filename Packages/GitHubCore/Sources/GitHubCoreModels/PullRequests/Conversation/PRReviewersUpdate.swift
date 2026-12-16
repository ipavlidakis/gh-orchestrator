/// The pull request's review requests after a reviewer mutation.
public struct PRReviewersUpdate: Codable, Equatable, Sendable {
    public let id: String
    public let reviewRequests: PRConnection<PRReviewRequest>

    package init(id: String, reviewRequests: PRConnection<PRReviewRequest>) {
        self.id = id
        self.reviewRequests = reviewRequests
    }
}
