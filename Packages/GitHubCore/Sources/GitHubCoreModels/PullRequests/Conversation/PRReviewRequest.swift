import Foundation

/// A request for an individual or team to review a pull request.
public struct PRReviewRequest: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    /// The requested account, when GitHub includes one and the request is for an individual.
    public let requestedReviewer: PRReviewer?
    /// Whether GitHub identified the requested reviewer as a team.
    public let isTeam: Bool
    /// The requested team, when the query asked for team details.
    public let team: PRTeam?
    /// Whether GitHub made the request for a code owner, when the query asked for it.
    public let asCodeOwner: Bool?

    private enum CodingKeys: String, CodingKey { case id, requestedReviewer, asCodeOwner }
    private enum ReviewerKeys: String, CodingKey { case type = "__typename", id, name, teamName, slug, avatarUrl, teamAvatarUrl, url }

    /// Decodes the review request and distinguishes team requests from account requests.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        asCodeOwner = try container.decodeIfPresent(Bool.self, forKey: .asCodeOwner)
        if container.contains(.requestedReviewer), try !container.decodeNil(forKey: .requestedReviewer) {
            let reviewer = try container.nestedContainer(keyedBy: ReviewerKeys.self, forKey: .requestedReviewer)
            isTeam = try reviewer.decodeIfPresent(String.self, forKey: .type) == "Team"
            requestedReviewer = isTeam ? nil : try container.decode(PRReviewer.self, forKey: .requestedReviewer)
            team = isTeam ? try Self.team(reviewer) : nil
        } else {
            isTeam = false
            requestedReviewer = nil
            team = nil
        }
    }

    // GitHub's reply uses aliases, because a team's name cannot be null and an account's can.
    private static func team(_ values: KeyedDecodingContainer<ReviewerKeys>) throws -> PRTeam? {
        guard let id = try values.decodeIfPresent(String.self, forKey: .id) else { return nil }
        return PRTeam(
            id: id,
            name: try values.decodeIfPresent(String.self, forKey: .teamName) ?? values.decode(String.self, forKey: .name),
            slug: try values.decode(String.self, forKey: .slug),
            avatarUrl: try values.decodeIfPresent(URL.self, forKey: .teamAvatarUrl) ?? values.decodeIfPresent(URL.self, forKey: .avatarUrl),
            url: try values.decodeIfPresent(URL.self, forKey: .url)
        )
    }

    /// Encodes team requests and individual review requests using their distinct shapes.
    public func encode(to encoder: any Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encodeIfPresent(asCodeOwner, forKey: .asCodeOwner)
        if isTeam {
            var reviewer = container.nestedContainer(keyedBy: ReviewerKeys.self, forKey: .requestedReviewer)
            try reviewer.encode("Team", forKey: .type)
            try reviewer.encodeIfPresent(team?.id, forKey: .id)
            try reviewer.encodeIfPresent(team?.name, forKey: .name)
            try reviewer.encodeIfPresent(team?.slug, forKey: .slug)
            try reviewer.encodeIfPresent(team?.avatarUrl, forKey: .avatarUrl)
            try reviewer.encodeIfPresent(team?.url, forKey: .url)
        } else {
            try container.encodeIfPresent(requestedReviewer, forKey: .requestedReviewer)
        }
    }
}
