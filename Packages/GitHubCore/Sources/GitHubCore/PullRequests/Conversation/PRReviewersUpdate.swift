/// The pull request's review requests after a reviewer mutation.
public struct PRReviewersUpdate: Decodable, Sendable {
    public let id: String
    public let reviewRequests: PRConnection<PRReviewRequest>
}
