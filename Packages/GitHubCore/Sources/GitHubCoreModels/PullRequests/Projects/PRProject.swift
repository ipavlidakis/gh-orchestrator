import Foundation

/// A GitHub project and, when requested, its Status field.
public struct PRProject: Codable, Equatable, Identifiable, Sendable {
    public let id: String
    public let title: String
    public let url: URL
    public let closed: Bool
    public let viewerCanUpdate: Bool
    /// The single-select field named Status, or `nil` when the project has none.
    public let field: StatusField?

    /// A project's Status field and its options in project order.
    public struct StatusField: Codable, Equatable, Identifiable, Sendable {
        public let id: String
        public let options: [Option]
    }

    /// One value of a Status field.
    public struct Option: Codable, Equatable, Identifiable, Sendable {
        public let id: String
        public let name: String
        /// GitHub's color name, such as `GREEN`.
        public let color: String
        public let description: String
    }

    private struct AnyField: Decodable { let id: String? }

    /// Decodes a project. A field named Status of another type arrives empty and is left out.
    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: CodingKeys.self)
        id = try values.decode(String.self, forKey: .id)
        title = try values.decode(String.self, forKey: .title)
        url = try values.decode(URL.self, forKey: .url)
        closed = try values.decode(Bool.self, forKey: .closed)
        viewerCanUpdate = try values.decode(Bool.self, forKey: .viewerCanUpdate)
        field = try values.decodeIfPresent(AnyField.self, forKey: .field)?.id == nil
            ? nil : values.decode(StatusField.self, forKey: .field)
    }
}
