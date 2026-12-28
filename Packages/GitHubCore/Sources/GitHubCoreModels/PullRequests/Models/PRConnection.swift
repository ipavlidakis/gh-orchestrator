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

    /// Decodes a connection page, skipping nodes that GitHub withheld.
    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        nodes = try container.decode([Element].self, forKey: .nodes).compactMap(\.node)
        pageInfo = try container.decode(PRPageInfo.self, forKey: .pageInfo)
    }

    /// A node, or nothing for null and for an empty object. GitHub returns an empty object for a type the query does not name.
    private struct Element: Decodable {
        let node: Node?

        init(from decoder: any Decoder) throws {
            let value = try decoder.singleValueContainer()
            let isHidden = value.decodeNil() || (try? value.decode([String: Ignored].self))?.isEmpty == true
            node = isHidden ? nil : try value.decode(Node.self)
        }
    }

    private struct Ignored: Decodable {
        init(from decoder: any Decoder) {}
    }
}

extension PRConnection: Encodable where Node: Encodable {}
extension PRConnection: Equatable where Node: Equatable {}
