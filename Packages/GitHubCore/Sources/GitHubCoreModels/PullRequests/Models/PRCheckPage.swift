/// Check contexts from one page of a pull request's current head commit.
public struct PRCheckPage: Decodable, Sendable {
    public let headRefOid: String?
    public let checks: PRConnection<PRCheck>
    /// The head and client session that supplied this check page.
    public private(set) var actionsRevision: DashboardPullRequestRevision?

    package func stamping(_ revision: DashboardPullRequestRevision) -> Self {
        var page = self
        page.actionsRevision = revision
        return page
    }

    /// Creates a page for a known head and connection.
    public init(headRefOid: String?, checks: PRConnection<PRCheck>) {
        self.headRefOid = headRefOid
        self.checks = checks
    }

    private enum CodingKeys: String, CodingKey { case headRefOid, commits }

    /// Decodes GitHub's head commit rollup, treating an absent rollup as an empty connection.
    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        headRefOid = try values.decodeIfPresent(String.self, forKey: .headRefOid)
        let commits = try values.decode(PRSummary.CommitConnection.self, forKey: .commits)
        checks = commits.nodes.first?.commit.statusCheckRollup?.contexts ?? PRConnection(
            nodes: [], pageInfo: PRPageInfo(hasNextPage: false, endCursor: nil)
        )
    }
}
