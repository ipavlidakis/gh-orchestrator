/// A request for an individual or team to review a pull request.
public struct PRReviewRequest: Codable, Equatable, Identifiable, Sendable {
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

    /// Encodes team requests and individual review requests using their distinct shapes.
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        if isTeam {
            var reviewer = container.nestedContainer(keyedBy: ReviewerKeys.self, forKey: .requestedReviewer)
            try reviewer.encode("Team", forKey: .type)
        } else {
            try container.encodeIfPresent(requestedReviewer, forKey: .requestedReviewer)
        }
    }
}
