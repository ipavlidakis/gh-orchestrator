/// A page of GraphQL nodes and the metadata needed to continue pagination.
public struct PRConnection<Node: Decodable & Sendable>: Decodable, Sendable {
    public let nodes: [Node]
    public let pageInfo: PRPageInfo

    /// Creates a connection page from decoded nodes and their pagination metadata.
    public init(nodes: [Node], pageInfo: PRPageInfo) {
        self.nodes = nodes
        self.pageInfo = pageInfo
    }

    private enum CodingKeys: String, CodingKey { case nodes, pageInfo }

    /// Decodes a connection page, skipping null nodes.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        nodes = try container.decode([Node?].self, forKey: .nodes).compactMap { $0 }
        pageInfo = try container.decode(PRPageInfo.self, forKey: .pageInfo)
    }
}

extension PRConnection: Encodable where Node: Encodable {}
extension PRConnection: Equatable where Node: Equatable {}
