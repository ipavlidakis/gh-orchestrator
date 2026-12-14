/// A request for an individual or team to review a pull request.
public struct PRReviewRequest: Decodable, Identifiable, Sendable {
    public let id: String
    /// The requested account, when GitHub includes one and the request is for an individual.
    public let requestedReviewer: PRReviewer?
    /// Whether GitHub identified the requested reviewer as a team.
    public let isTeam: Bool

    private enum CodingKeys: String, CodingKey { case id, requestedReviewer }
    private enum ReviewerKeys: String, CodingKey { case type = "__typename" }

    /// Decodes the review request and distinguishes team requests from account requests.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        if container.contains(.requestedReviewer), try !container.decodeNil(forKey: .requestedReviewer) {
            let reviewer = try container.nestedContainer(keyedBy: ReviewerKeys.self, forKey: .requestedReviewer)
            isTeam = try reviewer.decodeIfPresent(String.self, forKey: .type) == "Team"
            requestedReviewer = isTeam ? nil : try container.decode(PRReviewer.self, forKey: .requestedReviewer)
        } else {
            isTeam = false
            requestedReviewer = nil
        }
    }
}
