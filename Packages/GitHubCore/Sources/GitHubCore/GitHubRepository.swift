import Foundation

public struct GitHubRepository: Codable, Equatable, Hashable, Identifiable, Sendable {
    public let owner: String
    public let name: String

    public var id: String { normalizedLookupKey }
    public var fullName: String { "\(owner)/\(name)" }
    public var normalizedLookupKey: String { fullName.lowercased() }

    public init?(owner: String, name: String) {
        let owner = owner.trimmingCharacters(in: .whitespacesAndNewlines)
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.isRepositoryComponent(owner), Self.isRepositoryComponent(name) else { return nil }
        self.owner = owner
        self.name = name
    }

    public init?(rawValue: String) {
        let components = rawValue.split(separator: "/", omittingEmptySubsequences: false)
        guard components.count == 2 else { return nil }
        self.init(owner: String(components[0]), name: String(components[1]))
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let owner = try container.decode(String.self, forKey: .owner)
        let name = try container.decode(String.self, forKey: .name)
        guard let repository = Self(owner: owner, name: name) else {
            throw DecodingError.dataCorrupted(.init(
                codingPath: decoder.codingPath,
                debugDescription: "Expected a valid GitHub repository owner and name."
            ))
        }
        self = repository
    }

    private static let repositoryCharacters = CharacterSet(
        charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_."
    )

    private static func isRepositoryComponent(_ value: String) -> Bool {
        !value.isEmpty && value != "." && value != ".." &&
            value.unicodeScalars.allSatisfy(repositoryCharacters.contains)
    }
}
